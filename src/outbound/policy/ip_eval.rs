use super::OutboundPolicy;
use crate::outbound::allowlist::{has_exact_host, matches_hostname, matches_ip_or_cidr};
use crate::outbound::ip::{
    canonicalize_ip, classify_ip, is_blocked_metadata_hostname, normalize_hostname, IpClass,
};
use anyhow::{bail, Result};
use std::net::IpAddr;

impl OutboundPolicy {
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

        if self.is_allowed_in_strict_mode(ip, canonical, class, hostname) {
            return Ok(());
        }

        let reason = match class {
            IpClass::Loopback => "回环",
            IpClass::PrivateOrLocal => "私有网络",
            _ => unreachable!(),
        };

        bail!("出站请求已拦截：目标解析到禁止访问的{}地址", reason);
    }

    fn is_allowed_in_strict_mode(
        &self,
        ip: IpAddr,
        canonical: IpAddr,
        class: IpClass,
        hostname: Option<&str>,
    ) -> bool {
        // Strict mode (`block_private_outbound == true`): check explicit IP/CIDR allowlist.
        if matches_ip_or_cidr(&self.entries, canonical)
            || (canonical != ip && matches_ip_or_cidr(&self.entries, ip))
        {
            return true;
        }

        // Strict mode: hostname allowlist authorizes private/LAN ranges (and exact `localhost`
        // for loopback), while unconditional blocks above are never bypassed.
        if let Some(raw_host) = hostname {
            let norm_host = normalize_hostname(raw_host);
            if !norm_host.is_empty() && matches_hostname(&self.entries, &norm_host) {
                return match class {
                    IpClass::PrivateOrLocal => true,
                    IpClass::Loopback => {
                        norm_host == "localhost" && has_exact_host(&self.entries, "localhost")
                    }
                    _ => false,
                };
            }
        }

        false
    }
}
