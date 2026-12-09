use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaActivityRecord {
    #[serde(default)]
    pub id: i64,
    pub created_at: String,
    pub task_id: String,
    pub task_name: String,
    /// "added" | "updated" | "deleted" | "folder_deleted" | "spared"
    pub action: String,
    pub media_title: String,
    pub episode_label: String,
    pub file_name: String,
    pub rel_path: String,
    pub file_size: i64,
    pub meta_gc_count: usize,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibraryBrief {
    pub name: String,
    pub item_id: String,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibrarySummary {
    pub server_id: String,
    pub server_name: String,
    pub public_host: String,
    pub emby_server_uid: String,
    pub movie_count: i64,
    pub series_count: i64,
    pub episode_count: i64,
    pub libraries: Vec<EmbyLibraryBrief>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyPosterItem {
    pub server_id: String,
    pub server_name: String,
    pub emby_server_uid: String,
    pub item_id: String,
    pub name: String,
    pub item_type: String,
    pub year: Option<i64>,
    pub rating: Option<f64>,
    pub child_count: Option<i64>,
    pub library_id: String,
    pub library_name: String,
    pub date_created: String,
    pub has_primary_image: bool,
    pub poster_url: Option<String>,
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardMediaResp {
    pub emby_connected: bool,
    pub emby_summaries: Vec<EmbyLibrarySummary>,
    pub latest_items: Vec<EmbyPosterItem>,
    pub recent_added: Vec<MediaActivityRecord>,
    pub recent_deleted: Vec<MediaActivityRecord>,
    pub today_added_count: usize,
    pub today_deleted_count: usize,
}

/// Parses a relative STRM/video path like
/// `BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv`
/// into `(media_title, episode_label, file_name)`.
pub fn parse_media_title_and_episode(rel_path: &str) -> (String, String, String) {
    let norm = rel_path.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let file_name = parts.last().copied().unwrap_or("").to_string();
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_name)
        .to_string();

    // Pick series/movie folder name (skip `Season N` / `Specials` / pure 4-digit year folder like `1905`)
    let mut folder_title = String::new();
    for seg in parts.iter().take(parts.len().saturating_sub(1)).rev() {
        let low = seg.to_lowercase();
        let is_season = low.starts_with("season")
            || low.starts_with("special")
            || low == "sp"
            || low == "ova"
            || (seg.starts_with('S')
                && seg.len() <= 3
                && seg[1..].chars().all(|c| c.is_ascii_digit()));
        let is_year_only = seg.len() == 4 && seg.chars().all(|c| c.is_ascii_digit());
        if !is_season && !is_year_only {
            folder_title = seg.to_string();
            break;
        }
    }
    let raw_title = if folder_title.is_empty() {
        stem.clone()
    } else {
        folder_title
    };
    // Strip trailing ` (2026)` year tag for cleaner display & Emby title matching
    let clean_title = strip_trailing_year_tag(&raw_title);

    // Extract SxxExx / Exx / quality tag from filename stem
    let ep_label = extract_episode_badge(&stem);
    (clean_title, ep_label, file_name)
}

fn strip_trailing_year_tag(s: &str) -> String {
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

fn extract_episode_badge(stem: &str) -> String {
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
        (false, false) => format!("{} · {}", found_ep, quality),
        (false, true) => found_ep,
        (true, false) => quality.to_string(),
        (true, true) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_and_slash_only_paths() {
        assert_eq!(
            parse_media_title_and_episode(""),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            parse_media_title_and_episode("///"),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            parse_media_title_and_episode("\\\\\\"),
            (String::new(), String::new(), String::new())
        );
    }

    #[test]
    fn test_parse_series_with_season_year_and_quality() {
        let (title, ep, file) = parse_media_title_and_episode(
            "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv",
        );
        assert_eq!(title, "BanG.Dream!.YUME∞MITA");
        assert_eq!(ep, "S01E13 · 1080p");
        assert_eq!(file, "BanG.Dream!.YUME∞MITA S01E13 1080p.mkv");
    }

    #[test]
    fn test_parse_windows_backslash_path_and_lowercase_episode() {
        let (title, ep, file) = parse_media_title_and_episode(
            r"Shows\Breaking Bad (2008)\Season 02\Breaking.Bad.s02e05.2160p.mkv",
        );
        assert_eq!(title, "Breaking Bad");
        assert_eq!(ep, "S02E05 · 2160p");
        assert_eq!(file, "Breaking.Bad.s02e05.2160p.mkv");
    }

    #[test]
    fn test_parse_skips_season_special_sp_ova_short_s_and_year_folders() {
        let (title, ep, file) =
            parse_media_title_and_episode("Anime/Frieren (2023)/Specials/Frieren S00E01 720p.mp4");
        assert_eq!(title, "Frieren");
        assert_eq!(ep, "S00E01 · 720p");
        assert_eq!(file, "Frieren S00E01 720p.mp4");

        let (title2, ep2, file2) =
            parse_media_title_and_episode("Anime/Steins Gate (2011)/SP/OVA/S01/1905/clip.4K.mkv");
        assert_eq!(title2, "Steins Gate");
        assert_eq!(ep2, "2160p");
        assert_eq!(file2, "clip.4K.mkv");
    }

    #[test]
    fn test_parse_falls_back_to_stem_when_all_parent_folders_skipped() {
        let (title, ep, file) = parse_media_title_and_episode("2025/Inception (2010).mkv");
        assert_eq!(title, "Inception");
        assert_eq!(ep, "");
        assert_eq!(file, "Inception (2010).mkv");
    }

    #[test]
    fn test_parse_unicode_cjk_title_and_episode_without_quality() {
        let (title, ep, file) = parse_media_title_and_episode(
            "动漫/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E28.mkv",
        );
        assert_eq!(title, "葬送的芙莉莲");
        assert_eq!(ep, "S01E28");
        assert_eq!(file, "葬送的芙莉莲 S01E28.mkv");
    }

    #[test]
    fn test_strip_trailing_year_tag_edge_cases() {
        assert_eq!(strip_trailing_year_tag("Dune (2021)"), "Dune");
        assert_eq!(strip_trailing_year_tag("  Dune (2021)  "), "Dune");
        assert_eq!(
            strip_trailing_year_tag("The Office (US)"),
            "The Office (US)"
        );
        assert_eq!(strip_trailing_year_tag("(2021)"), "(2021)");
        assert_eq!(strip_trailing_year_tag("NoYear"), "NoYear");
    }

    #[test]
    fn test_extract_episode_badge_variants() {
        assert_eq!(extract_episode_badge("Show.S01E02.1080p"), "S01E02 · 1080p");
        assert_eq!(extract_episode_badge("Show.s10e100.4K"), "S10E100 · 2160p");
        assert_eq!(extract_episode_badge("Show.S03E09"), "S03E09");
        assert_eq!(extract_episode_badge("Movie.2024.720p.BluRay"), "720p");
        assert_eq!(extract_episode_badge("Movie.2024.BluRay"), "");
    }
}
