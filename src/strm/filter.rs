use std::collections::HashSet;
use std::path::Path;

pub fn parse_ext_set(raw: &str) -> HashSet<String> {
    raw.split(|c: char| matches!(c, ';' | '；' | ',' | '，') || c.is_whitespace())
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.trim_start_matches('.').is_empty())
        .map(|s| {
            if s.starts_with('.') {
                s
            } else {
                format!(".{}", s)
            }
        })
        .collect()
}

pub fn parse_keywords(raw: &str) -> Vec<String> {
    raw.split([';', '；'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn file_ext_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}

/// Checks if a relative path belongs to a Blu-ray BDMV/VIDEO_TS raw disc fragment folder
pub fn is_bdmv_or_dvd_fragment(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_uppercase();
    const FRAGMENT_SEGMENTS: &[&str] = &[
        "BDMV/STREAM/",
        "BDMV/CLIPINF/",
        "BDMV/PLAYLIST/",
        "BDMV/BACKUP/",
        "VIDEO_TS/",
    ];
    FRAGMENT_SEGMENTS.iter().any(|seg| {
        norm.starts_with(seg)
            || norm
                .strip_prefix('/')
                .is_some_and(|rest| rest.starts_with(seg))
            || norm.contains(&format!("/{seg}"))
    })
}

pub fn is_excluded_by_keywords(rel_path: &str, keywords: &[String]) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let lower = rel_path.to_lowercase();
    keywords.iter().any(|kw| {
        if kw.is_empty() {
            return false;
        }
        if kw.chars().any(|c| c.is_uppercase()) {
            lower.contains(&kw.to_lowercase())
        } else {
            lower.contains(kw)
        }
    })
}
