use regex::Regex;
use std::sync::OnceLock;

pub(super) fn extract_source(scan: &str) -> Option<(String, Option<usize>)> {
    static RE_REMUX: OnceLock<Regex> = OnceLock::new();
    static RE_SOURCE: OnceLock<Regex> = OnceLock::new();

    let re_remux = RE_REMUX.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])((?:bd[\s._-]*)?remux)(?:[^a-z0-9]|$)").unwrap()
    });
    if let Some(caps) = re_remux.captures(scan) {
        let end = caps.get(1).map(|m| m.end());
        return Some(("REMUX".to_string(), end));
    }

    let re_source = RE_SOURCE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(bd[\s._-]*remux|remux|uhd[\s._-]*blu[\s._-]*ray|blu[\s._-]*ray|bd[\s._-]*rip|bdmv|web[\s._-]*dl|webrip|hdtv|tvrip|dvdrip)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    let m_match = re_source.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = if m.contains("uhd") {
        "UHD BluRay"
    } else if m.contains("blu") {
        "BluRay"
    } else if m.contains("bdmv") {
        "BDMV"
    } else if m.contains("bd") && m.contains("rip") {
        "BDRip"
    } else if m.contains("webrip") {
        "WEBRip"
    } else if m.contains("web") {
        "WEB-DL"
    } else if m.contains("hdtv") {
        "HDTV"
    } else if m.contains("tvrip") {
        "TVRip"
    } else {
        "DVDRip"
    };
    Some((label.to_string(), Some(m_match.end())))
}
