use std::collections::HashSet;
use std::path::Path;

pub fn parse_ext_set(raw: &str) -> HashSet<String> {
    raw.replace('；', ";")
        .split([';', ',', ' '])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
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
    raw.replace('；', ";")
        .split(';')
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
    norm.contains("/BDMV/STREAM/")
        || norm.contains("/BDMV/CLIPINF/")
        || norm.contains("/BDMV/PLAYLIST/")
        || norm.contains("/BDMV/BACKUP/")
        || norm.starts_with("BDMV/STREAM/")
        || norm.contains("/VIDEO_TS/")
}

pub fn is_excluded_by_keywords(rel_path: &str, keywords: &[String]) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let lower = rel_path.to_lowercase();
    keywords.iter().any(|kw| lower.contains(kw))
}
