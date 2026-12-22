use super::allowlist::{
    has_exact_host, matches_hostname, matches_ip_or_cidr, parse_allowlist_entry, parse_bool_str,
    AllowlistEntry,
};
use super::ip::{
    canonicalize_ip, classify_ip, is_blocked_metadata_hostname, normalize_hostname, IpClass,
};
use anyhow::{anyhow, bail, Result};
use std::net::{IpAddr, Ipv4Addr};
use url::{Host, Url};

/// Environment variable for supplying additional trusted LAN hosts or CIDR ranges
/// (comma- or semicolon-separated) when strict private outbound blocking is enabled.
pub const OUTBOUND_ALLOWLIST_ENV: &str = "STRMFLOW_OUTBOUND_ALLOWLIST";

/// Environment variable for enabling opt-in strict blocking of private LAN / Docker /
/// CGNAT / loopback outbound targets (`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`).
pub const BLOCK_PRIVATE_OUTBOUND_ENV: &str = "STRMFLOW_BLOCK_PRIVATE_OUTBOUND";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
        Self::from_config_and_env_with(block_private_outbound, config_entries, |key| {
            std::env::var(key).ok()
        })
    }

    pub(crate) fn from_config_and_env_with<F>(
        block_private_outbound: bool,
        config_entries: &[String],
        mut env_lookup: F,
    ) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        let effective_block_private = env_lookup(BLOCK_PRIVATE_OUTBOUND_ENV)
            .as_deref()
            .and_then(parse_bool_str)
            .unwrap_or(block_private_outbound);
        let mut combined = config_entries.to_vec();
        if let Some(env_val) = env_lookup(OUTBOUND_ALLOWLIST_ENV) {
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
            bail!("出站 URL 不能为空");
        }
        if trimmed.chars().any(|c| c.is_control()) {
            bail!("出站 URL 包含非法控制字符");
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
            bail!("不允许的出站 URL 协议（仅支持 http:// 和 https://）");
        };
        if after_scheme.is_empty()
            || after_scheme.starts_with('/')
            || after_scheme.starts_with('\\')
        {
            bail!("出站 URL 缺少有效主机名");
        }

        let parsed = Url::parse(trimmed).map_err(|_| anyhow!("出站 URL 格式无效"))?;

        match parsed.scheme() {
            "http" | "https" => {}
            scheme => {
                bail!("不允许的出站 URL 协议 '{}'（仅支持 http 和 https）", scheme);
            }
        }

        if !parsed.username().is_empty() || parsed.password().is_some() {
            bail!("出站 URL 不允许包含内嵌凭据");
        }

        let host = parsed
            .host()
            .ok_or_else(|| anyhow!("出站 URL 缺少有效主机名"))?;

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
                    bail!("出站 URL 包含无效主机名");
                }
                if is_blocked_metadata_hostname(&norm) {
                    bail!(
                        "出站请求已拦截：目标主机 '{}' 是禁止访问的云元数据端点",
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
            bail!("代理 URL 不能为空");
        }
        if trimmed.chars().any(|c| c.is_control()) {
            bail!("代理 URL 包含非法控制字符");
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
                anyhow!("不允许的代理 URL 协议（仅支持 http、https、socks5、socks5h）")
            })?;
        if after_scheme.is_empty()
            || after_scheme.starts_with('/')
            || after_scheme.starts_with('\\')
        {
            bail!("代理 URL 缺少有效主机名");
        }

        let parsed = Url::parse(trimmed).map_err(|_| anyhow!("代理 URL 格式无效"))?;
        match parsed.scheme() {
            "http" | "https" | "socks5" | "socks5h" => {}
            scheme => {
                bail!(
                    "不允许的代理 URL 协议 '{}'（仅支持 http、https、socks5、socks5h）",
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
                .map_err(|_| anyhow!("代理 URL 格式无效"))?,
            _ => parsed.clone(),
        };

        let host = host_check_url
            .host()
            .ok_or_else(|| anyhow!("代理 URL 缺少有效主机名"))?;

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
                    bail!("代理 URL 包含无效主机名");
                }
                if let Ok(ip) = norm.parse::<IpAddr>() {
                    self.check_ip(ip, None)?;
                } else if is_blocked_metadata_hostname(&norm) {
                    bail!(
                        "出站请求已拦截：目标主机 '{}' 是禁止访问的云元数据端点",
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
                    "出站请求已拦截：目标主机 '{}' 是禁止访问的云元数据端点",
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
                    IpClass::LinkLocalOrMetadata => "链路本地/云元数据",
                    IpClass::Unspecified => "未指定",
                    IpClass::Multicast => "组播",
                    IpClass::Reserved => "保留/广播",
                    _ => unreachable!(),
                };
                bail!("出站请求已拦截：目标解析到禁止访问的{}地址", reason);
            }
            IpClass::PrivateOrLocal | IpClass::Loopback => {
                if !self.block_private_outbound {
                    return Ok(());
                }
            }
        }

        // Strict mode (`block_private_outbound == true`): check explicit IP/CIDR allowlist.
        if matches_ip_or_cidr(&self.entries, canonical)
            || (canonical != ip && matches_ip_or_cidr(&self.entries, ip))
        {
            return Ok(());
        }

        // Strict mode: hostname allowlist authorizes private/LAN ranges (and exact `localhost`
        // for loopback), while unconditional blocks above are never bypassed.
        if let Some(raw_host) = hostname {
            let norm_host = normalize_hostname(raw_host);
            if !norm_host.is_empty() && matches_hostname(&self.entries, &norm_host) {
                match class {
                    IpClass::PrivateOrLocal => return Ok(()),
                    IpClass::Loopback
                        if norm_host == "localhost"
                            && has_exact_host(&self.entries, "localhost") =>
                    {
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }

        let reason = match class {
            IpClass::Loopback => "回环",
            IpClass::PrivateOrLocal => "私有网络",
            _ => unreachable!(),
        };

        bail!("出站请求已拦截：目标解析到禁止访问的{}地址", reason);
    }
}
