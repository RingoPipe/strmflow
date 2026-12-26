use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

const KNOWN_MEDIA_OR_SUB_EXTS: &[&str] = &[
    "strm", "mkv", "mp4", "avi", "ts", "m2ts", "mts", "iso", "mov", "wmv", "flv", "rmvb", "rm",
    "webm", "m4v", "mpg", "mpeg", "vob", "ogm", "divx", "ass", "srt", "ssa", "sup", "sub", "idx",
    "vtt", "smi",
];

pub(in crate::models) fn strip_known_media_extension(file_name: &str) -> &str {
    let trimmed = file_name.trim();
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        if !stem.is_empty()
            && KNOWN_MEDIA_OR_SUB_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        {
            return stem.trim();
        }
    }
    trimmed
}

pub(super) fn is_season_episode_token(seg: &str) -> bool {
    static RE_SEASON_EP_EXACT: OnceLock<Regex> = OnceLock::new();
    let re = RE_SEASON_EP_EXACT
        .get_or_init(|| Regex::new(r"(?i)^S\d{1,2}E\d{1,4}(?:[-~]E?\d{1,4})?$").unwrap());
    re.is_match(seg.trim())
}

pub(in crate::models) fn contains_season_episode_token(text: &str) -> bool {
    static RE_SEASON_EP_TOKEN: OnceLock<Regex> = OnceLock::new();
    let re = RE_SEASON_EP_TOKEN.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^A-Za-z0-9])S\d{1,2}E\d{1,4}(?:[^A-Za-z0-9]|$)").unwrap()
    });
    re.is_match(text)
}

pub(super) fn is_season_folder(seg: &str) -> bool {
    let trimmed = seg.trim();
    let low = trimmed.to_lowercase();
    low.starts_with("season")
        || low.starts_with("special")
        || low == "sp"
        || low == "ova"
        || (trimmed.starts_with('S')
            && (2..=3).contains(&trimmed.len())
            && trimmed[1..].chars().all(|c| c.is_ascii_digit()))
}

pub(super) fn is_year_only_folder(seg: &str) -> bool {
    seg.len() == 4 && seg.chars().all(|c| c.is_ascii_digit())
}

/// Parses a relative STRM/video path like
/// `BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv`
/// into `(media_title, episode_label, file_name)`.
#[must_use]
pub fn parse_media_title_and_episode(rel_path: &str) -> (String, String, String) {
    let norm = rel_path.replace('\\', "/");
    let parts: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let file_name = parts.last().copied().unwrap_or("").to_string();
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_name);

    // Pick series/movie folder name (skip `Season N` / `Specials` / pure 4-digit year folder like `1905`)
    let mut folder_title = String::new();
    for seg in parts.iter().take(parts.len().saturating_sub(1)).rev() {
        if !is_season_folder(seg) && !is_year_only_folder(seg) {
            folder_title = (*seg).to_string();
            break;
        }
    }
    let raw_title = if folder_title.is_empty() {
        stem
    } else {
        folder_title.as_str()
    };
    // Strip trailing ` (2026)` year tag for cleaner display & Emby title matching
    let clean_title = strip_trailing_year_tag(raw_title);

    // Extract SxxExx / Exx / quality tag from filename stem
    let ep_label = extract_episode_badge(stem);
    (clean_title, ep_label, file_name)
}

pub(super) fn strip_trailing_year_tag(s: &str) -> String {
    let t = s.trim();
    if t.ends_with(')') && t.len() > 7 {
        if let Some(pos) = t.rfind('(') {
            let inside = &t[pos + 1..t.len() - 1];
            if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                return t[..pos].trim().to_string();
            }
        }
    }
    t.to_string()
}

pub(super) fn extract_episode_badge(stem: &str) -> String {
    let bytes = stem.as_bytes();
    let mut found_ep = String::new();
    for i in 0..bytes.len() {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 4 < bytes.len() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && (bytes[j] == b'E' || bytes[j] == b'e') {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    found_ep = stem[i..k].to_uppercase();
                    break;
                }
            }
        }
    }
    let lower = stem.to_lowercase();
    let quality = if lower.contains("2160p") || lower.contains("4k") {
        "2160p"
    } else if lower.contains("1080p") {
        "1080p"
    } else if lower.contains("720p") {
        "720p"
    } else {
        ""
    };
    match (found_ep.is_empty(), quality.is_empty()) {
        (false, false) => format!("{found_ep} · {quality}"),
        (false, true) => found_ep,
        (true, false) => quality.to_string(),
        (true, true) => String::new(),
    }
}
