use super::ip::{canonicalize_ip, normalize_hostname};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AllowlistEntry {
    Ip(IpAddr),
    V4Cidr { network: u32, mask: u32 },
    V6Cidr { network: u128, mask: u128 },
    Host(String),
    HostSuffix(String),
}

pub(super) fn parse_bool_str(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn strip_balanced_brackets(raw: &str) -> Option<&str> {
    if let Some(rest) = raw.strip_prefix('[') {
        rest.strip_suffix(']')
    } else if raw.ends_with(']') {
        None
    } else {
        Some(raw)
    }
}

fn is_valid_allowlist_host_body(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('.')
        && !host.contains("..")
        && !host.contains('*')
        && !host.contains(char::is_whitespace)
        && !host.chars().any(|c| c.is_control())
}

pub(super) fn parse_allowlist_entry(raw: &str) -> Option<AllowlistEntry> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Check CIDR notation (e.g. "192.168.1.0/24" or "fd00::/8")
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let prefix_len: u8 = prefix_part.trim().parse().ok()?;
        let ip_clean = strip_balanced_brackets(ip_part.trim())?;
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
    if let Some(ip_clean) = strip_balanced_brackets(trimmed) {
        if let Ok(ip) = ip_clean.parse::<IpAddr>() {
            return Some(AllowlistEntry::Ip(canonicalize_ip(ip)));
        }
    }

    // Reject unbalanced brackets even if they fall through to hostname parsing
    if trimmed.contains('[') || trimmed.contains(']') {
        return None;
    }

    // Check wildcard domain suffix ("*.lan" or ".lan")
    let lower = normalize_hostname(trimmed);
    if let Some(rest) = lower.strip_prefix("*.") {
        if is_valid_allowlist_host_body(rest) {
            return Some(AllowlistEntry::HostSuffix(format!(".{}", rest)));
        }
        return None;
    }
    if let Some(rest) = lower.strip_prefix('.') {
        if is_valid_allowlist_host_body(rest) {
            return Some(AllowlistEntry::HostSuffix(format!(".{}", rest)));
        }
        return None;
    }

    if is_valid_allowlist_host_body(&lower) {
        Some(AllowlistEntry::Host(lower))
    } else {
        None
    }
}

pub(super) fn matches_ip_or_cidr(entries: &[AllowlistEntry], ip: IpAddr) -> bool {
    entries.iter().any(|entry| match (entry, ip) {
        (AllowlistEntry::Ip(allowed), candidate) => *allowed == candidate,
        (AllowlistEntry::V4Cidr { network, mask }, IpAddr::V4(v4)) => {
            (u32::from(v4) & *mask) == *network
        }
        (AllowlistEntry::V6Cidr { network, mask }, IpAddr::V6(v6)) => {
            (u128::from(v6) & *mask) == *network
        }
        _ => false,
    })
}

pub(super) fn matches_hostname(entries: &[AllowlistEntry], norm_host: &str) -> bool {
    entries.iter().any(|entry| match entry {
        AllowlistEntry::Host(h) => h == norm_host,
        // `suffix` is stored with a leading dot (e.g. ".lan")
        AllowlistEntry::HostSuffix(suffix) => {
            norm_host.ends_with(suffix.as_str()) && norm_host.len() > suffix.len()
        }
        _ => false,
    })
}

pub(super) fn has_exact_host(entries: &[AllowlistEntry], target: &str) -> bool {
    entries
        .iter()
        .any(|e| matches!(e, AllowlistEntry::Host(h) if h == target))
}
