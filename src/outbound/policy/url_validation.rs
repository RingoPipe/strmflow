use super::OutboundPolicy;
use crate::outbound::ip::{is_blocked_metadata_hostname, normalize_hostname};
use anyhow::{anyhow, bail, Result};
use std::net::{IpAddr, Ipv4Addr};
use url::{Host, Url};

fn strip_scheme_prefix<'a>(trimmed: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|prefix| {
        trimmed
            .get(..prefix.len())
            .filter(|p| p.eq_ignore_ascii_case(prefix))
            .map(|_| &trimmed[prefix.len()..])
    })
}

fn has_missing_authority(after_scheme: &str) -> bool {
    after_scheme.is_empty() || after_scheme.starts_with('/') || after_scheme.starts_with('\\')
}

fn is_invalid_domain_hostname(raw_domain: &str, norm: &str) -> bool {
    norm.is_empty()
        || raw_domain.starts_with('.')
        || raw_domain.contains("..")
        || norm.contains(char::is_whitespace)
        || norm.chars().any(|c| c.is_control())
}

impl OutboundPolicy {
    fn validate_host(&self, host: Host<&str>, invalid_host_msg: &str) -> Result<()> {
        match host {
            Host::Ipv4(v4) => {
                self.check_ip(IpAddr::V4(v4), None)?;
            }
            Host::Ipv6(v6) => {
                self.check_ip(IpAddr::V6(v6), None)?;
            }
            Host::Domain(domain) => {
                let norm = normalize_hostname(domain);
                if is_invalid_domain_hostname(domain, &norm) {
                    bail!("{}", invalid_host_msg);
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
        Ok(())
    }

    /// Validates an outbound HTTP/HTTPS URL before a request is dispatched.
    ///
    /// - Only `http` and `https` schemes are permitted.
    /// - Embedded credentials (`user:pass@host`) are rejected.
    /// - Missing or malformed hosts, port 0, and cloud metadata hostnames are rejected.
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

        let after_scheme = strip_scheme_prefix(trimmed, &["https://", "http://"])
            .ok_or_else(|| anyhow!("不允许的出站 URL 协议（仅支持 http:// 和 https://）"))?;
        if has_missing_authority(after_scheme) {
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

        if parsed.port() == Some(0) {
            bail!("出站 URL 端口无效");
        }

        let host = parsed
            .host()
            .ok_or_else(|| anyhow!("出站 URL 缺少有效主机名"))?;
        self.validate_host(host, "出站 URL 包含无效主机名")?;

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

        let after_scheme =
            strip_scheme_prefix(trimmed, &["https://", "http://", "socks5h://", "socks5://"])
                .ok_or_else(|| {
                    anyhow!("不允许的代理 URL 协议（仅支持 http、https、socks5、socks5h）")
                })?;
        if has_missing_authority(after_scheme) {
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

        if parsed.port() == Some(0) {
            bail!("代理 URL 端口无效");
        }

        let host = parsed
            .host()
            .ok_or_else(|| anyhow!("代理 URL 缺少有效主机名"))?;

        // Non-special URL schemes (`socks5`, `socks5h`) do not run WHATWG IPv4 host
        // normalization in `url::Url` and do not treat `\` as an authority delimiter.
        // Reject raw backslashes in the authority to prevent parser differentials, then
        // validate `parsed`'s own host and re-parse domain hosts with `http://` so
        // obfuscated IPv4 literals (decimal/hex/octal) are always classified identically.
        if matches!(parsed.scheme(), "socks5" | "socks5h") {
            let authority_end = after_scheme
                .find(['/', '?', '#'])
                .unwrap_or(after_scheme.len());
            if after_scheme[..authority_end].contains('\\') {
                bail!("代理 URL 格式无效");
            }
            if let Host::Domain(domain) = host {
                let normalized_host_url = Url::parse(&format!("http://{}/", domain))
                    .map_err(|_| anyhow!("代理 URL 格式无效"))?;
                let reparsed_host = normalized_host_url
                    .host()
                    .ok_or_else(|| anyhow!("代理 URL 缺少有效主机名"))?;
                self.validate_host(reparsed_host, "代理 URL 包含无效主机名")?;
            }
        }

        self.validate_host(host, "代理 URL 包含无效主机名")?;

        Ok(parsed)
    }
}
