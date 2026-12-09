use anyhow::{anyhow, bail, Result};
use parking_lot::RwLock;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use url::{Host, Url};

/// Environment variable for supplying additional trusted LAN hosts or CIDR ranges
/// (comma- or semicolon-separated).
pub const OUTBOUND_ALLOWLIST_ENV: &str = "STRMFLOW_OUTBOUND_ALLOWLIST";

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
    entries: Vec<AllowlistEntry>,
}

impl OutboundPolicy {
    pub fn from_entries(raw_entries: &[String]) -> Self {
        let mut entries = Vec::new();
        for raw in raw_entries {
            for token in raw.split([',', ';', '\n']) {
                if let Some(parsed) = parse_allowlist_entry(token) {
                    entries.push(parsed);
                }
            }
        }
        Self { entries }
    }

    pub fn from_config_and_env(config_entries: &[String]) -> Self {
        let mut combined = config_entries.to_vec();
        if let Ok(env_val) = std::env::var(OUTBOUND_ALLOWLIST_ENV) {
            if !env_val.trim().is_empty() {
                combined.push(env_val);
            }
        }
        Self::from_entries(&combined)
    }

    /// Validates an outbound HTTP/HTTPS URL before a request is dispatched.
    ///
    /// - Only `http` and `https` schemes are permitted.
    /// - Embedded credentials (`user:pass@host`) are rejected.
    /// - Missing or malformed hosts are rejected.
    /// - Literal IPv4/IPv6 hosts are validated immediately against IP blocking rules
    ///   and the configured allowlist (since HTTP clients bypass DNS resolution for IP literals).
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
        if after_scheme.is_empty() || after_scheme.starts_with('/') || after_scheme.starts_with('\\') {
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
            }
        }

        Ok(parsed)
    }

    /// Validates a resolved or literal IP address against default SSRF blocking rules
    /// and any administrator-configured allowlist entries.
    pub fn check_ip(&self, ip: IpAddr, hostname: Option<&str>) -> Result<()> {
        let canonical = canonicalize_ip(ip);
        let class = classify_ip(canonical);

        if class == IpClass::Public {
            return Ok(());
        }

        // Explicit IP or CIDR allowlist entries can authorize any explicitly listed range
        // (including specific LAN CIDRs, loopback, or metadata IPs if the admin explicitly lists them).
        if self.matches_ip_or_cidr(canonical) || (canonical != ip && self.matches_ip_or_cidr(ip)) {
            return Ok(());
        }

        // Hostname allowlist entries authorize self-hosted LAN/private services,
        // while keeping cloud metadata (169.254.0.0/16, fe80::/10) and loopback blocked
        // unless explicitly allowlisted by IP/CIDR (or exact `localhost` for loopback).
        if let Some(raw_host) = hostname {
            let norm_host = normalize_hostname(raw_host);
            if !norm_host.is_empty() && self.matches_hostname(&norm_host) {
                match class {
                    IpClass::PrivateOrLocal => return Ok(()),
                    IpClass::Loopback if norm_host == "localhost" && self.has_exact_host("localhost") => {
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }

        let reason = match class {
            IpClass::Loopback => "loopback",
            IpClass::LinkLocalOrMetadata => "link-local/metadata",
            IpClass::Unspecified => "unspecified",
            IpClass::Multicast => "multicast",
            IpClass::PrivateOrLocal => "private network",
            IpClass::Reserved => "reserved",
            IpClass::Public => unreachable!(),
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
            let addrs = (lookup)(host.clone()).await.map_err(|e| {
                Box::new(e) as Box<dyn std::error::Error + Send + Sync>
            })?;

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("DNS resolution returned no addresses for '{}'", host),
                )) as Box<dyn std::error::Error + Send + Sync>);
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

fn normalize_hostname(raw: &str) -> String {
    raw.trim()
        .trim_end_matches('.')
        .to_ascii_lowercase()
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
                let mask = u32::MAX.checked_shl(32 - u32::from(prefix_len)).unwrap_or(0);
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

        assert!(policy.validate_url("https://api.example.com/webhook").is_ok());
        assert!(policy.validate_url("http://93.184.216.34:8080/hook").is_ok());
    }

    #[test]
    fn blocks_loopback_metadata_unspecified_multicast_and_private_ranges_by_default() {
        let policy = OutboundPolicy::default();

        let blocked_urls = [
            // IPv4 loopback
            "http://127.0.0.1:5572/rc/noop",
            "http://127.255.255.254/test",
            // Decimal IPv4 loopback normalized by url::Url
            "http://2130706433/test",
            // IPv4 link-local & cloud metadata
            "http://169.254.169.254/latest/meta-data/",
            "http://169.254.0.1/",
            // IPv4 unspecified
            "http://0.0.0.0:8080/",
            "http://0.1.2.3/",
            // IPv4 multicast & broadcast
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            // IPv4 RFC 1918 private & CGNAT
            "http://10.0.0.1:8096/",
            "http://172.16.0.1:8096/",
            "http://172.31.255.254:8096/",
            "http://192.168.1.100:5244/",
            "http://100.64.0.1/",
            // IPv6 loopback, unspecified, link-local, ULA, multicast
            "http://[::1]:8096/",
            "http://[::]:8096/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://[fd12:3456:789a::1]/",
            "http://[ff02::1]/",
            // IPv4-mapped IPv6 bypass attempts
            "http://[::ffff:127.0.0.1]:8096/",
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://[::ffff:192.168.1.10]:5244/",
            "http://[::ffff:10.0.0.1]:5572/",
        ];

        for u in blocked_urls {
            assert!(
                policy.validate_url(u).is_err(),
                "expected SSRF URL to be blocked by default: {}",
                u
            );
        }

        // Public IPv4 and IPv6 addresses remain allowed by default
        assert!(policy.validate_url("https://1.1.1.1/").is_ok());
        assert!(policy.validate_url("https://[2606:4700:4700::1111]/").is_ok());
    }

    #[test]
    fn allowlist_permits_configured_lan_hosts_and_cidrs_while_keeping_metadata_and_loopback_blocked() {
        let policy = OutboundPolicy::from_entries(&[
            "192.168.1.0/24".to_string(),
            "10.0.5.10".to_string(),
            "fd00::/8".to_string(),
            "emby.local".to_string(),
            "*.lan".to_string(),
            // Overly broad /0 must be ignored
            "0.0.0.0/0".to_string(),
            "::/0".to_string(),
        ]);

        // Allowlisted LAN IP/CIDRs succeed
        assert!(policy.validate_url("http://192.168.1.50:8096/emby").is_ok());
        assert!(policy.validate_url("http://10.0.5.10:5572/rc/noop").is_ok());
        assert!(policy.validate_url("http://[fd00::42]:5244/").is_ok());

        // Non-allowlisted private IPs remain blocked
        assert!(policy.validate_url("http://192.168.2.50:8096/").is_err());
        assert!(policy.validate_url("http://10.0.5.11:5572/").is_err());

        // Loopback and cloud metadata remain blocked by default even with LAN allowlist enabled
        assert!(policy.validate_url("http://127.0.0.1:8080/").is_err());
        assert!(policy.validate_url("http://[::1]:8080/").is_err());
        assert!(policy.validate_url("http://169.254.169.254/latest/meta-data/").is_err());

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

        // Explicit admin override for loopback or metadata works when explicitly listed
        let explicit_policy = OutboundPolicy::from_entries(&[
            "127.0.0.1".to_string(),
            "169.254.169.254".to_string(),
        ]);
        assert!(explicit_policy.validate_url("http://127.0.0.1:5572/").is_ok());
        assert!(explicit_policy.validate_url("http://169.254.169.254/").is_ok());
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

        let policy = Arc::new(RwLock::new(OutboundPolicy::default()));
        let resolve_calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = resolve_calls.clone();

        // Simulate DNS rebinding: resolve returns 127.0.0.1 for an external-looking domain
        let resolver = ValidatingDnsResolver::with_lookup(policy.clone(), move |_host| {
            let calls = calls_clone.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)])
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(resolver))
            .build()
            .unwrap();

        let url = format!("http://rebind.attacker.example:{}/secret", addr.port());
        // Pre-request URL validation passes for the public-looking domain...
        assert!(policy.read().validate_url(&url).is_ok());

        // ...but the actual request is blocked at DNS resolution time before any TCP connection!
        let err = client.get(&url).send().await.unwrap_err();
        assert!(
            resolve_calls.load(Ordering::SeqCst) >= 1,
            "custom DNS resolver should have been invoked"
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "local listener must receive zero connections when DNS rebinds to loopback"
        );
        assert!(
            err.is_connect() || err.to_string().contains("disallowed"),
            "unexpected error: {}",
            err
        );

        server.abort();
    }
}
