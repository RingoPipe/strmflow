use anyhow::{anyhow, bail, Result};
use parking_lot::RwLock;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use url::{Host, Url};

/// Environment variable for supplying additional trusted LAN hosts or CIDR ranges
/// (comma- or semicolon-separated) when strict private outbound blocking is enabled.
pub const OUTBOUND_ALLOWLIST_ENV: &str = "STRMFLOW_OUTBOUND_ALLOWLIST";

/// Environment variable for enabling opt-in strict blocking of private LAN / Docker /
/// CGNAT / loopback outbound targets (`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`).
pub const BLOCK_PRIVATE_OUTBOUND_ENV: &str = "STRMFLOW_BLOCK_PRIVATE_OUTBOUND";

/// Maximum number of HTTP redirects followed for outbound requests.
pub const MAX_REDIRECT_HOPS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
enum AllowlistEntry {
    Ip(IpAddr),
    V4Cidr { network: u32, mask: u32 },
    V6Cidr { network: u128, mask: u128 },
    Host(String),
    HostSuffix(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpClass {
    Public,
    Loopback,
    LinkLocalOrMetadata,
    Unspecified,
    Multicast,
    PrivateOrLocal,
    Reserved,
}

#[derive(Debug, Clone, Default)]
pub struct OutboundPolicy {
    block_private_outbound: bool,
    entries: Vec<AllowlistEntry>,
}

impl OutboundPolicy {
    pub fn from_options(block_private_outbound: bool, raw_entries: &[String]) -> Self {
        let mut entries = Vec::new();
        for raw in raw_entries {
            for token in raw.split([',', ';', '\n']) {
                if let Some(parsed) = parse_allowlist_entry(token) {
                    entries.push(parsed);
                }
            }
        }
        Self {
            block_private_outbound,
            entries,
        }
    }

    #[cfg(test)]
    pub fn from_entries(raw_entries: &[String]) -> Self {
        Self::from_options(false, raw_entries)
    }

    pub fn from_config_and_env(block_private_outbound: bool, config_entries: &[String]) -> Self {
        let effective_block_private =
            parse_env_bool(BLOCK_PRIVATE_OUTBOUND_ENV).unwrap_or(block_private_outbound);
        let mut combined = config_entries.to_vec();
        if let Ok(env_val) = std::env::var(OUTBOUND_ALLOWLIST_ENV) {
            if !env_val.trim().is_empty() {
                combined.push(env_val);
            }
        }
        Self::from_options(effective_block_private, &combined)
    }

    /// Validates an outbound HTTP/HTTPS URL before a request is dispatched.
    ///
    /// - Only `http` and `https` schemes are permitted.
    /// - Embedded credentials (`user:pass@host`) are rejected.
    /// - Missing or malformed hosts and cloud metadata hostnames are rejected.
    /// - Literal IPv4/IPv6 hosts are validated immediately against IP blocking rules
    ///   and the configured policy (since HTTP clients bypass DNS resolution for IP literals).
    pub fn validate_url(&self, raw_url: &str) -> Result<Url> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            bail!("Outbound URL is empty");
        }
        if trimmed.chars().any(|c| c.is_control()) {
            bail!("Outbound URL contains invalid control characters");
        }

        let after_scheme = if let Some(rest) = trimmed
            .get(..8)
            .filter(|p| p.eq_ignore_ascii_case("https://"))
            .map(|_| &trimmed[8..])
        {
            rest
        } else if let Some(rest) = trimmed
            .get(..7)
            .filter(|p| p.eq_ignore_ascii_case("http://"))
            .map(|_| &trimmed[7..])
        {
            rest
        } else {
            bail!("Outbound URL scheme is not allowed (only http:// and https:// are permitted)");
        };
        if after_scheme.is_empty()
            || after_scheme.starts_with('/')
            || after_scheme.starts_with('\\')
        {
            bail!("Outbound URL is missing a valid host");
        }

        let parsed = Url::parse(trimmed).map_err(|_| anyhow!("Invalid outbound URL"))?;

        match parsed.scheme() {
            "http" | "https" => {}
            scheme => {
                bail!(
                    "Outbound URL scheme '{}' is not allowed (only http and https are permitted)",
                    scheme
                );
            }
        }

        if !parsed.username().is_empty() || parsed.password().is_some() {
            bail!("Outbound URL must not contain embedded credentials");
        }

        let host = parsed
            .host()
            .ok_or_else(|| anyhow!("Outbound URL is missing a valid host"))?;

        match host {
            Host::Ipv4(v4) => {
                self.check_ip(IpAddr::V4(v4), None)?;
            }
            Host::Ipv6(v6) => {
                self.check_ip(IpAddr::V6(v6), None)?;
            }
            Host::Domain(domain) => {
                let norm = normalize_hostname(domain);
                if norm.is_empty()
                    || norm.contains(char::is_whitespace)
                    || norm.chars().any(|c| c.is_control())
                {
                    bail!("Outbound URL contains an invalid host");
                }
                if is_blocked_metadata_hostname(&norm) {
                    bail!(
                        "Outbound request blocked: destination host '{}' is a disallowed cloud metadata endpoint",
                        norm
                    );
                }
            }
        }

        Ok(parsed)
    }

    /// Validates an outbound proxy URL (`http`, `https`, `socks5`, `socks5h`) against
    /// SSRF blocking rules and the configured `OutboundPolicy`.
    ///
    /// Unlike `validate_url`, proxy URLs are permitted to use `socks5`/`socks5h` schemes
    /// and may include proxy authentication credentials (`user:pass@host`).
    pub fn validate_proxy_url(&self, raw_url: &str) -> Result<Url> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            bail!("Proxy URL is empty");
        }
        if trimmed.chars().any(|c| c.is_control()) {
            bail!("Proxy URL contains invalid control characters");
        }

        let after_scheme = ["https://", "http://", "socks5h://", "socks5://"]
            .into_iter()
            .find_map(|prefix| {
                trimmed
                    .get(..prefix.len())
                    .filter(|p| p.eq_ignore_ascii_case(prefix))
                    .map(|_| &trimmed[prefix.len()..])
            })
            .ok_or_else(|| {
                anyhow!(
                    "Proxy URL scheme is not allowed (only http, https, socks5, socks5h are permitted)"
                )
            })?;
        if after_scheme.is_empty()
            || after_scheme.starts_with('/')
            || after_scheme.starts_with('\\')
        {
            bail!("Proxy URL is missing a valid host");
        }

        let parsed = Url::parse(trimmed).map_err(|_| anyhow!("Invalid proxy URL"))?;
        match parsed.scheme() {
            "http" | "https" | "socks5" | "socks5h" => {}
            scheme => {
                bail!(
                    "Proxy URL scheme '{}' is not allowed (only http, https, socks5, socks5h are permitted)",
                    scheme
                );
            }
        }

        // Non-special URL schemes (`socks5`, `socks5h`) do not run WHATWG IPv4 host
        // normalization in `url::Url`, which leaves literal IPs (including decimal/hex forms)
        // as `Host::Domain`. Re-parse the authority with `http://` so IP literals are always
        // classified and validated identically across all proxy schemes.
        let host_check_url = match parsed.scheme() {
            "socks5" | "socks5h" => Url::parse(&format!("http://{}", after_scheme))
                .map_err(|_| anyhow!("Invalid proxy URL"))?,
            _ => parsed.clone(),
        };

        let host = host_check_url
            .host()
            .ok_or_else(|| anyhow!("Proxy URL is missing a valid host"))?;

        match host {
            Host::Ipv4(v4) => {
                self.check_ip(IpAddr::V4(v4), None)?;
            }
            Host::Ipv6(v6) => {
                self.check_ip(IpAddr::V6(v6), None)?;
            }
            Host::Domain(domain) => {
                let norm = normalize_hostname(domain);
                if norm.is_empty()
                    || norm.contains(char::is_whitespace)
                    || norm.chars().any(|c| c.is_control())
                {
                    bail!("Proxy URL contains an invalid host");
                }
                if let Ok(ip) = norm.parse::<IpAddr>() {
                    self.check_ip(ip, None)?;
                } else if is_blocked_metadata_hostname(&norm) {
                    bail!(
                        "Outbound request blocked: destination host '{}' is a disallowed cloud metadata endpoint",
                        norm
                    );
                } else if norm == "localhost" || norm.ends_with(".localhost") {
                    self.check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some(&norm))?;
                }
            }
        }

        Ok(parsed)
    }

    /// Validates a resolved or literal IP address against unconditional SSRF blocking rules
    /// and (when `block_private_outbound` is enabled) private/loopback rules + allowlist.
    pub fn check_ip(&self, ip: IpAddr, hostname: Option<&str>) -> Result<()> {
        if let Some(raw_host) = hostname {
            let norm_host = normalize_hostname(raw_host);
            if is_blocked_metadata_hostname(&norm_host) {
                bail!(
                    "Outbound request blocked: destination host '{}' is a disallowed cloud metadata endpoint",
                    norm_host
                );
            }
        }

        let canonical = canonicalize_ip(ip);
        let class = classify_ip(canonical);

        match class {
            IpClass::Public => return Ok(()),
            // Unconditionally blocked regardless of self-hosted mode or allowlist.
            IpClass::LinkLocalOrMetadata
            | IpClass::Unspecified
            | IpClass::Multicast
            | IpClass::Reserved => {
                let reason = match class {
                    IpClass::LinkLocalOrMetadata => "link-local/metadata",
                    IpClass::Unspecified => "unspecified",
                    IpClass::Multicast => "multicast",
                    IpClass::Reserved => "reserved/broadcast",
                    _ => unreachable!(),
                };
                bail!(
                    "Outbound request blocked: destination resolves to a disallowed {} address",
                    reason
                );
            }
            IpClass::PrivateOrLocal | IpClass::Loopback => {
                if !self.block_private_outbound {
                    return Ok(());
                }
            }
        }

        // Strict mode (`block_private_outbound == true`): check explicit IP/CIDR allowlist.
        if self.matches_ip_or_cidr(canonical) || (canonical != ip && self.matches_ip_or_cidr(ip)) {
            return Ok(());
        }

        // Strict mode: hostname allowlist authorizes private/LAN ranges (and exact `localhost`
        // for loopback), while unconditional blocks above are never bypassed.
        if let Some(raw_host) = hostname {
            let norm_host = normalize_hostname(raw_host);
            if !norm_host.is_empty() && self.matches_hostname(&norm_host) {
                match class {
                    IpClass::PrivateOrLocal => return Ok(()),
                    IpClass::Loopback
                        if norm_host == "localhost" && self.has_exact_host("localhost") =>
                    {
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }

        let reason = match class {
            IpClass::Loopback => "loopback",
            IpClass::PrivateOrLocal => "private network",
            _ => unreachable!(),
        };

        bail!(
            "Outbound request blocked: destination resolves to a disallowed {} address",
            reason
        );
    }

    fn matches_ip_or_cidr(&self, ip: IpAddr) -> bool {
        for entry in &self.entries {
            match (entry, ip) {
                (AllowlistEntry::Ip(allowed), candidate) if *allowed == candidate => return true,
                (AllowlistEntry::V4Cidr { network, mask }, IpAddr::V4(v4)) => {
                    if (u32::from(v4) & *mask) == *network {
                        return true;
                    }
                }
                (AllowlistEntry::V6Cidr { network, mask }, IpAddr::V6(v6)) => {
                    if (u128::from(v6) & *mask) == *network {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn matches_hostname(&self, norm_host: &str) -> bool {
        for entry in &self.entries {
            match entry {
                AllowlistEntry::Host(h) if h == norm_host => return true,
                AllowlistEntry::HostSuffix(suffix) => {
                    // `suffix` is stored with a leading dot (e.g. ".lan")
                    if norm_host.ends_with(suffix.as_str()) && norm_host.len() > suffix.len() {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn has_exact_host(&self, target: &str) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e, AllowlistEntry::Host(h) if h == target))
    }
}

type AsyncLookupFn = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>
        + Send
        + Sync,
>;

/// Custom `reqwest::dns::Resolve` implementation that validates every resolved IP
/// against the live `OutboundPolicy` at socket connection time, preventing DNS rebinding.
#[derive(Clone)]
pub struct ValidatingDnsResolver {
    policy: Arc<RwLock<OutboundPolicy>>,
    lookup: AsyncLookupFn,
}

impl ValidatingDnsResolver {
    pub fn new(policy: Arc<RwLock<OutboundPolicy>>) -> Self {
        let lookup: AsyncLookupFn = Arc::new(|host: String| {
            Box::pin(async move {
                let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
                Ok(addrs.collect())
            })
        });
        Self { policy, lookup }
    }

    #[cfg(test)]
    pub fn with_lookup<F, Fut>(policy: Arc<RwLock<OutboundPolicy>>, lookup: F) -> Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::io::Result<Vec<SocketAddr>>> + Send + 'static,
    {
        let lookup: AsyncLookupFn = Arc::new(move |host: String| Box::pin(lookup(host)));
        Self { policy, lookup }
    }
}

impl Resolve for ValidatingDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy.clone();
        let lookup = self.lookup.clone();
        Box::pin(async move {
            let host = name.as_str().to_string();
            let addrs = (lookup)(host.clone())
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("DNS resolution returned no addresses for '{}'", host),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let guard = policy.read();
            for addr in &addrs {
                guard.check_ip(addr.ip(), Some(&host)).map_err(|e| {
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        e.to_string(),
                    )) as Box<dyn std::error::Error + Send + Sync>
                })?;
            }

            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

/// Builds a `reqwest` redirect policy that validates every redirect hop against
/// the live `OutboundPolicy` and caps the redirect chain at `MAX_REDIRECT_HOPS`.
pub fn build_redirect_policy(policy: Arc<RwLock<OutboundPolicy>>) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Outbound request blocked: exceeded maximum redirect hops ({})",
                    MAX_REDIRECT_HOPS
                ),
            ));
        }
        let next_url = attempt.url().as_str();
        if let Err(err) = policy.read().validate_url(next_url) {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                err.to_string(),
            ));
        }
        attempt.follow()
    })
}

/// Truncates an upstream response body for server-side diagnostic logging only.
pub fn truncate_body_for_log(body: &str, max_chars: usize) -> String {
    let cleaned: String = body
        .chars()
        .take(max_chars)
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    if body.chars().count() > max_chars {
        format!("{}...(truncated)", cleaned)
    } else {
        cleaned
    }
}

fn parse_env_bool(var_name: &str) -> Option<bool> {
    let val = std::env::var(var_name).ok()?;
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn is_blocked_metadata_hostname(norm_host: &str) -> bool {
    matches!(
        norm_host,
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata.azure.internal"
            | "metadata.aws.internal"
    ) || norm_host.ends_with(".metadata.google.internal")
        || norm_host.ends_with(".metadata.goog")
}

fn normalize_hostname(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn parse_allowlist_entry(raw: &str) -> Option<AllowlistEntry> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Check CIDR notation (e.g. "192.168.1.0/24" or "fd00::/8")
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let prefix_len: u8 = prefix_part.trim().parse().ok()?;
        let ip_clean = ip_part.trim().trim_start_matches('[').trim_end_matches(']');
        let ip: IpAddr = ip_clean.parse().ok()?;
        return match ip {
            IpAddr::V4(v4) => {
                // Reject /0 to prevent accidentally disabling all IPv4 SSRF checks
                if prefix_len == 0 || prefix_len > 32 {
                    return None;
                }
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(prefix_len))
                    .unwrap_or(0);
                let network = u32::from(v4) & mask;
                Some(AllowlistEntry::V4Cidr { network, mask })
            }
            IpAddr::V6(v6) => {
                // Reject /0 to prevent accidentally disabling all IPv6 SSRF checks
                if prefix_len == 0 || prefix_len > 128 {
                    return None;
                }
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(prefix_len))
                    .unwrap_or(0);
                let network = u128::from(v6) & mask;
                Some(AllowlistEntry::V6Cidr { network, mask })
            }
        };
    }

    // Check exact IP literal (optionally bracketed for IPv6)
    let ip_clean = trimmed.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_clean.parse::<IpAddr>() {
        return Some(AllowlistEntry::Ip(canonicalize_ip(ip)));
    }

    // Check wildcard domain suffix ("*.lan" or ".lan")
    let lower = normalize_hostname(trimmed);
    if let Some(rest) = lower.strip_prefix("*.") {
        if !rest.is_empty() && !rest.contains('*') {
            return Some(AllowlistEntry::HostSuffix(format!(".{}", rest)));
        }
        return None;
    }
    if let Some(rest) = lower.strip_prefix('.') {
        if !rest.is_empty() && !rest.contains('*') {
            return Some(AllowlistEntry::HostSuffix(format!(".{}", rest)));
        }
        return None;
    }

    if !lower.contains('*') && !lower.contains(char::is_whitespace) {
        Some(AllowlistEntry::Host(lower))
    } else {
        None
    }
}

fn canonicalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return IpAddr::V4(mapped);
            }
            // Handle deprecated IPv4-compatible IPv6 (::a.b.c.d), excluding :: and ::1
            let segs = v6.segments();
            if segs[0..6] == [0, 0, 0, 0, 0, 0] && !v6.is_unspecified() && !v6.is_loopback() {
                if let Some(compat) = v6.to_ipv4() {
                    return IpAddr::V4(compat);
                }
            }
            IpAddr::V6(v6)
        }
    }
}

fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(v4) => classify_ipv4(v4),
        IpAddr::V6(v6) => classify_ipv6(v6),
    }
}

fn classify_ipv4(v4: Ipv4Addr) -> IpClass {
    let o = v4.octets();
    // 0.0.0.0/8 (unspecified / "this network")
    if o[0] == 0 {
        return IpClass::Unspecified;
    }
    // 127.0.0.0/8 (loopback)
    if o[0] == 127 {
        return IpClass::Loopback;
    }
    // 169.254.0.0/16 (link-local & cloud metadata 169.254.169.254)
    if o[0] == 169 && o[1] == 254 {
        return IpClass::LinkLocalOrMetadata;
    }
    // 224.0.0.0/4 (multicast)
    if (224..=239).contains(&o[0]) {
        return IpClass::Multicast;
    }
    // RFC 1918 private ranges + RFC 6598 shared/CGNAT (100.64.0.0/10)
    if o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 100 && (64..=127).contains(&o[1]))
    {
        return IpClass::PrivateOrLocal;
    }
    // Reserved, broadcast (255.255.255.255), documentation, benchmarking
    if o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
    {
        return IpClass::Reserved;
    }
    IpClass::Public
}

fn classify_ipv6(v6: Ipv6Addr) -> IpClass {
    if v6.is_unspecified() {
        return IpClass::Unspecified;
    }
    if v6.is_loopback() {
        return IpClass::Loopback;
    }
    if v6.is_multicast() {
        return IpClass::Multicast;
    }
    // AWS IPv6 IMDSv2 (fd00:ec2::254) must be unconditionally blocked before ULA check
    const AWS_IPV6_IMDS: Ipv6Addr = Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);
    if v6 == AWS_IPV6_IMDS {
        return IpClass::LinkLocalOrMetadata;
    }
    let segs = v6.segments();
    // fe80::/10 (link-local)
    if (segs[0] & 0xffc0) == 0xfe80 {
        return IpClass::LinkLocalOrMetadata;
    }
    // fc00::/7 (Unique Local Address / ULA)
    if (segs[0] & 0xfe00) == 0xfc00 {
        return IpClass::PrivateOrLocal;
    }
    // 2001:db8::/32 (documentation)
    if segs[0] == 0x2001 && segs[1] == 0x0db8 {
        return IpClass::Reserved;
    }
    IpClass::Public
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    #[test]
    fn rejects_disallowed_schemes_credentials_and_malformed_urls() {
        let policy = OutboundPolicy::default();

        for bad in [
            "",
            "   ",
            "not-a-url",
            "file:///etc/passwd",
            "ftp://example.com/file",
            "gopher://127.0.0.1:6379/_INFO",
            "javascript:alert(1)",
            "http://user:pass@example.com/hook",
            "https://admin@example.com/hook",
            "http://:secret@example.com/hook",
            "http:///no-host",
            "http://example.com\n/injected",
        ] {
            assert!(
                policy.validate_url(bad).is_err(),
                "expected URL to be rejected: {}",
                bad
            );
        }

        assert!(policy
            .validate_url("https://api.example.com/webhook")
            .is_ok());
        assert!(policy
            .validate_url("http://93.184.216.34:8080/hook")
            .is_ok());
    }

    #[test]
    fn default_self_hosted_policy_allows_lan_docker_loopback_and_unconditionally_blocks_metadata() {
        let policy = OutboundPolicy::default();

        // Unconditionally blocked even in default self-hosted mode
        let unconditionally_blocked = [
            // Cloud metadata hostnames
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://metadata.goog/computeMetadata/v1/",
            "http://METADATA.GOOGLE.INTERNAL./computeMetadata/v1/",
            // IPv4 link-local & cloud metadata
            "http://169.254.169.254/latest/meta-data/",
            "http://169.254.0.1/",
            // IPv6 link-local & AWS IPv6 IMDSv2
            "http://[fe80::1]/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            // IPv4 & IPv6 unspecified
            "http://0.0.0.0:8080/",
            "http://0.1.2.3/",
            "http://[::]:8096/",
            // IPv4 & IPv6 multicast & broadcast
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            "http://[ff02::1]/",
            // IPv4-mapped IPv6 bypass attempts for metadata / unspecified / multicast
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://[::ffff:0.0.0.0]:8080/",
            "http://[::ffff:224.0.0.1]/",
        ];

        for u in unconditionally_blocked {
            assert!(
                policy.validate_url(u).is_err(),
                "expected URL to be unconditionally blocked by default: {}",
                u
            );
        }

        // Self-hosted LAN / Docker / CGNAT / loopback / public integrations work out of the box
        let allowed_by_default = [
            "http://emby:8096/emby/System/Info",
            "http://127.0.0.1:5572/rc/noop",
            "http://127.0.0.1:5244/api/public/settings",
            "http://[::1]:8096/",
            "http://10.0.0.1:8096/",
            "http://172.16.0.1:8096/",
            "http://172.31.255.254:8096/",
            "http://192.168.1.100:5244/",
            "http://100.64.0.1:8096/",
            "http://[fc00::1]:8096/",
            "http://[fd12:3456:789a::1]:8096/",
            "https://1.1.1.1/",
            "https://[2606:4700:4700::1111]/",
        ];

        for u in allowed_by_default {
            assert!(
                policy.validate_url(u).is_ok(),
                "expected self-hosted/public URL to be allowed by default: {}",
                u
            );
        }

        // Unconditional blocks cannot be bypassed even if listed in outbound_allowlist
        let permissive_allowlist = OutboundPolicy::from_entries(&[
            "169.254.169.254".to_string(),
            "fd00:ec2::254".to_string(),
            "metadata.google.internal".to_string(),
            "0.0.0.0".to_string(),
        ]);
        assert!(permissive_allowlist
            .validate_url("http://169.254.169.254/latest/meta-data/")
            .is_err());
        assert!(permissive_allowlist
            .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
            .is_err());
        assert!(permissive_allowlist
            .validate_url("http://metadata.google.internal/computeMetadata/v1/")
            .is_err());
        assert!(permissive_allowlist
            .validate_url("http://0.0.0.0:8080/")
            .is_err());
    }

    #[test]
    fn strict_mode_blocks_private_and_loopback_unless_allowlisted_while_keeping_metadata_blocked() {
        let strict_empty = OutboundPolicy::from_options(true, &[]);
        for blocked in [
            "http://127.0.0.1:5572/rc/noop",
            "http://2130706433/test",
            "http://[::1]:8096/",
            "http://10.0.0.1:8096/",
            "http://172.16.0.1:8096/",
            "http://192.168.1.100:5244/",
            "http://100.64.0.1/",
            "http://[fc00::1]/",
            "http://[::ffff:127.0.0.1]:8096/",
            "http://[::ffff:192.168.1.10]:5244/",
        ] {
            assert!(
                strict_empty.validate_url(blocked).is_err(),
                "expected private/loopback URL to be blocked in strict mode: {}",
                blocked
            );
        }

        let policy = OutboundPolicy::from_options(
            true,
            &[
                "192.168.1.0/24".to_string(),
                "10.0.5.10".to_string(),
                "fd00::/8".to_string(),
                "emby.local".to_string(),
                "*.lan".to_string(),
                // Overly broad /0 must be ignored
                "0.0.0.0/0".to_string(),
                "::/0".to_string(),
            ],
        );

        // Allowlisted LAN IP/CIDRs succeed
        assert!(policy.validate_url("http://192.168.1.50:8096/emby").is_ok());
        assert!(policy.validate_url("http://10.0.5.10:5572/rc/noop").is_ok());
        assert!(policy.validate_url("http://[fd00::42]:5244/").is_ok());

        // AWS IPv6 IMDSv2 remains unconditionally blocked even when fd00::/8 is allowlisted!
        assert!(policy
            .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
            .is_err());

        // Non-allowlisted private IPs remain blocked
        assert!(policy.validate_url("http://192.168.2.50:8096/").is_err());
        assert!(policy.validate_url("http://10.0.5.11:5572/").is_err());

        // Loopback and cloud metadata remain blocked in strict mode unless loopback is allowlisted
        assert!(policy.validate_url("http://127.0.0.1:8080/").is_err());
        assert!(policy.validate_url("http://[::1]:8080/").is_err());
        assert!(policy
            .validate_url("http://169.254.169.254/latest/meta-data/")
            .is_err());

        // Hostname allowlist permits private LAN IPs for that host...
        assert!(policy
            .check_ip("192.168.50.5".parse().unwrap(), Some("emby.local"))
            .is_ok());
        assert!(policy
            .check_ip("10.10.0.2".parse().unwrap(), Some("alist.lan"))
            .is_ok());
        // ...but NEVER lets an allowlisted hostname bypass metadata or loopback checks
        assert!(policy
            .check_ip("169.254.169.254".parse().unwrap(), Some("emby.local"))
            .is_err());
        assert!(policy
            .check_ip("127.0.0.1".parse().unwrap(), Some("emby.local"))
            .is_err());

        // Explicit admin override for loopback works in strict mode, while metadata stays blocked
        let explicit_policy = OutboundPolicy::from_options(
            true,
            &["127.0.0.1".to_string(), "169.254.169.254".to_string()],
        );
        assert!(explicit_policy
            .validate_url("http://127.0.0.1:5572/")
            .is_ok());
        assert!(explicit_policy
            .validate_url("http://169.254.169.254/")
            .is_err());
    }

    #[tokio::test]
    async fn dns_rebinding_is_blocked_at_resolution_time_before_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                    .await;
            }
        });

        // 1. Default policy blocks DNS rebinding to cloud metadata (169.254.169.254)
        let default_policy = Arc::new(RwLock::new(OutboundPolicy::default()));
        let meta_calls = Arc::new(AtomicUsize::new(0));
        let meta_calls_clone = meta_calls.clone();
        let meta_resolver =
            ValidatingDnsResolver::with_lookup(default_policy.clone(), move |_host| {
                let calls = meta_calls_clone.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(vec![SocketAddr::new(
                        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
                        0,
                    )])
                }
            });
        let meta_client = reqwest::Client::builder()
            .no_proxy()
            .redirect(build_redirect_policy(default_policy.clone()))
            .dns_resolver(Arc::new(meta_resolver))
            .build()
            .unwrap();
        let meta_url = "http://rebind-meta.attacker.example/latest/meta-data/";
        assert!(default_policy.read().validate_url(meta_url).is_ok());
        let meta_err = meta_client.get(meta_url).send().await.unwrap_err();
        assert!(meta_calls.load(Ordering::SeqCst) >= 1);
        assert!(
            meta_err.is_connect() || meta_err.to_string().contains("disallowed"),
            "unexpected metadata rebind error: {}",
            meta_err
        );

        // 2. Strict policy blocks DNS rebinding to loopback before any TCP connection
        let strict_policy = Arc::new(RwLock::new(OutboundPolicy::from_options(true, &[])));
        let resolve_calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = resolve_calls.clone();

        let resolver = ValidatingDnsResolver::with_lookup(strict_policy.clone(), move |_host| {
            let calls = calls_clone.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)])
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(build_redirect_policy(strict_policy.clone()))
            .dns_resolver(Arc::new(resolver))
            .build()
            .unwrap();

        let url = format!("http://rebind.attacker.example:{}/secret", addr.port());
        assert!(strict_policy.read().validate_url(&url).is_ok());

        let err = client.get(&url).send().await.unwrap_err();
        assert!(
            resolve_calls.load(Ordering::SeqCst) >= 1,
            "custom DNS resolver should have been invoked"
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "local listener must receive zero connections when DNS rebinds to loopback in strict mode"
        );
        assert!(
            err.is_connect() || err.to_string().contains("disallowed"),
            "unexpected error: {}",
            err
        );

        server.abort();
    }

    #[test]
    fn validate_proxy_url_enforces_schemes_metadata_and_strict_mode() {
        let default_policy = OutboundPolicy::default();

        // Supported proxy schemes (including embedded proxy credentials and self-hosted LAN/loopback)
        for ok in [
            "http://127.0.0.1:7890",
            "http://proxyuser:proxypass@127.0.0.1:7890",
            "https://proxy.example.com:8443",
            "socks5://192.168.1.50:1080",
            "socks5h://proxy.internal:1080",
            "http://localhost:7890",
        ] {
            assert!(
                default_policy.validate_proxy_url(ok).is_ok(),
                "expected proxy URL to be allowed in default mode: {}",
                ok
            );
        }

        // Disallowed schemes and unconditionally blocked cloud metadata / link-local / unspecified
        for bad in [
            "",
            "ftp://proxy.example.com:21",
            "file:///etc/passwd",
            "gopher://127.0.0.1:6379/_INFO",
            "http:///no-host",
            "http://169.254.169.254:80",
            "socks5://169.254.169.254:1080",
            "http://[::ffff:169.254.169.254]:80",
            "http://[fd00:ec2::254]:80",
            "http://metadata.google.internal:80",
            "http://0.0.0.0:7890",
        ] {
            assert!(
                default_policy.validate_proxy_url(bad).is_err(),
                "expected proxy URL to be rejected in default mode: {}",
                bad
            );
        }

        // Strict mode blocks loopback and private IPs unless explicitly allowlisted
        let strict_policy = OutboundPolicy::from_options(true, &[]);
        for blocked in [
            "http://127.0.0.1:7890",
            "http://user:pass@127.0.0.1:7890",
            "http://[::1]:7890",
            "http://localhost:7890",
            "http://sub.localhost:7890",
            "http://10.0.0.1:7890",
            "socks5://172.16.0.1:1080",
            "socks5h://192.168.1.10:1080",
        ] {
            assert!(
                strict_policy.validate_proxy_url(blocked).is_err(),
                "expected proxy URL to be blocked in strict mode: {}",
                blocked
            );
        }

        let strict_allowlisted = OutboundPolicy::from_options(
            true,
            &["192.168.1.10".to_string(), "localhost".to_string()],
        );
        assert!(strict_allowlisted
            .validate_proxy_url("socks5h://192.168.1.10:1080")
            .is_ok());
        assert!(strict_allowlisted
            .validate_proxy_url("http://localhost:7890")
            .is_ok());
        assert!(strict_allowlisted
            .validate_proxy_url("http://169.254.169.254:80")
            .is_err());
    }
}
