use crate::strm::file_ext_lower;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const KNOWN_DASH_SUFFIXES: &[&str] = &[
    "-thumb.",
    "-poster.",
    "-fanart.",
    "-banner.",
    "-landscape.",
    "-clearlogo.",
    "-clearart.",
    "-logo.",
    "-disc.",
    "-backdrop.",
    "-mediainfo.",
];

const SUBTITLE_EXTS: &[&str] = &[".ass", ".srt", ".ssa", ".sup", ".sub", ".idx", ".vtt"];

pub(in crate::metadata) const FOLDER_PUBLIC_FILES: &[&str] = &[
    "tvshow.nfo",
    "season.nfo",
    "movie.nfo",
    "poster.jpg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.png",
    "fanart.jpg",
    "fanart.png",
    "backdrop.jpg",
    "backdrop.png",
    "banner.jpg",
    "banner.png",
    "landscape.jpg",
    "landscape.png",
    "logo.png",
    "logo.svg",
    "clearlogo.png",
    "clearlogo.svg",
    "clearart.png",
    "disc.png",
    "theme.mp3",
    "theme.flac",
];

pub(in crate::metadata) const FOLDER_PUBLIC_SUBDIRS: &[&str] = &[
    "extrafanart",
    "extrathumbs",
    "backdrops",
    "actors",
    ".actors",
    "trailers",
    "theme-music",
    "trickplay",
];

/// Strict Stem Boundary Check (Tier 1):
/// Ensures deleting `E01` never matches `E010.nfo`, and deleting `钢铁侠` never matches `钢铁侠2.nfo`.
#[must_use]
pub fn is_paired_to_stem(candidate_file_name: &str, stem: &str) -> bool {
    if stem.is_empty() {
        return false;
    }
    let Some(rest) = candidate_file_name.strip_prefix(stem) else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    let rest_lower = rest.to_lowercase();
    if rest_lower == ".strm" {
        return false; // Never match another .strm via metadata pairing
    }
    if rest_lower.starts_with('.') {
        // e.g. "<stem>.nfo", "<stem>.zh-CN.ass", "<stem>.trickplay"
        return true;
    }
    if KNOWN_DASH_SUFFIXES
        .iter()
        .any(|p| rest_lower.starts_with(p))
    {
        return true;
    }
    // Emby/Jellyfin bif: `<stem>-320-10.bif`
    if rest_lower.starts_with('-') && rest_lower.ends_with(".bif") {
        return true;
    }
    false
}

/// Checks if a file is technical stream cache (`-mediainfo.json` / `.bif` / `.trickplay`)
/// that MUST be purged on same-name wash/upgrade (`v2` video replacement).
#[must_use]
pub fn is_stream_tech_cache(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    lower.ends_with("-mediainfo.json")
        || lower.ends_with(".mediainfo.json")
        || lower.ends_with(".bif")
        || lower.ends_with(".trickplay")
}

/// Extracts shared episode/movie base stem for Multi-Version Shared Metadata (Tier 3).
/// Example: `凡人修仙传 - S01E01 - 2160p.WEB-DL` -> Some(`凡人修仙传 - S01E01`) or `S01E01`.
#[must_use]
pub fn extract_shared_episode_or_base_prefix(stem: &str) -> Option<String> {
    static EP_RE: OnceLock<Regex> = OnceLock::new();
    let re = EP_RE.get_or_init(|| {
        Regex::new(r"(?i)^(.*?S\d{1,3}E\d{1,4})\b").expect("valid episode prefix regex")
    });
    if let Some(caps) = re.captures(stem) {
        let prefix = caps.get(1)?.as_str().trim_end_matches([' ', '-', '_']);
        if !prefix.is_empty() && prefix.len() < stem.len() {
            return Some(prefix.to_string());
        }
    }
    // Movie multi-version convention: `Movie Name (2024) - 2160p Bluray` -> `Movie Name (2024)`
    if let Some((base, _variant)) = stem.split_once(" - ") {
        let trimmed = base.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

#[must_use]
pub fn is_subtitle_file(name: &str) -> bool {
    let ext = file_ext_lower(name);
    SUBTITLE_EXTS.contains(&ext.as_str())
}

pub(in crate::metadata) fn matches_any_paired_stem(fname: &str, stems: &HashSet<String>) -> bool {
    if stems.is_empty() {
        return false;
    }
    for (idx, _) in fname.match_indices(['.', '-']) {
        if idx == 0 {
            continue;
        }
        let candidate_stem = &fname[..idx];
        if stems.contains(candidate_stem) && is_paired_to_stem(fname, candidate_stem) {
            return true;
        }
    }
    false
}
