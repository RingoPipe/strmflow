use crate::strm::file_ext_lower;
use regex::Regex;
#[cfg(test)]
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::OnceLock;
use walkdir::WalkDir;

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

pub(super) const FOLDER_PUBLIC_FILES: &[&str] = &[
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

pub(super) const FOLDER_PUBLIC_SUBDIRS: &[&str] = &[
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
pub fn is_paired_to_stem(candidate_file_name: &str, stem: &str) -> bool {
    if stem.is_empty() || !candidate_file_name.starts_with(stem) {
        return false;
    }
    let rest = &candidate_file_name[stem.len()..];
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
pub fn is_stream_tech_cache(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    lower.ends_with("-mediainfo.json")
        || lower.ends_with(".mediainfo.json")
        || lower.ends_with(".bif")
        || lower.ends_with(".trickplay")
}

/// Extracts shared episode/movie base stem for Multi-Version Shared Metadata (Tier 3).
/// Example: `凡人修仙传 - S01E01 - 2160p.WEB-DL` -> Some(`凡人修仙传 - S01E01`) or `S01E01`.
pub fn extract_shared_episode_or_base_prefix(stem: &str) -> Option<String> {
    static EP_RE: OnceLock<Regex> = OnceLock::new();
    let re = EP_RE.get_or_init(|| Regex::new(r"(?i)^(.*?S\d{1,3}E\d{1,4})\b").unwrap());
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

pub(super) fn is_subtitle_file(name: &str) -> bool {
    let ext = file_ext_lower(name);
    SUBTITLE_EXTS.contains(&ext.as_str())
}

#[cfg(test)]
static COUNT_SURVIVING_CALLS_BY_DIR: OnceLock<parking_lot::Mutex<HashMap<PathBuf, usize>>> =
    OnceLock::new();

#[cfg(test)]
pub(crate) fn test_count_surviving_calls_for_dir(dir: &Path) -> usize {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .get(dir)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_reset_count_surviving_calls_for_dir(dir: &Path) {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .remove(dir);
}

#[cfg(test)]
static READ_DIR_CALLS_BY_DIR: OnceLock<parking_lot::Mutex<HashMap<PathBuf, usize>>> =
    OnceLock::new();

#[cfg(test)]
pub(crate) fn test_read_dir_calls_for_dir(dir: &Path) -> usize {
    READ_DIR_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .get(dir)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_reset_read_dir_calls_for_dir(dir: &Path) {
    READ_DIR_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .remove(dir);
}

pub(super) fn tracked_read_dir(dir: &Path) -> std::io::Result<std::fs::ReadDir> {
    #[cfg(test)]
    {
        let map = READ_DIR_CALLS_BY_DIR.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
        *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
    }
    std::fs::read_dir(dir)
}

pub(super) fn is_ignored_aux_dirname(name_lower: &str) -> bool {
    matches!(name_lower, "trailers" | "extras" | "sample")
}

fn is_ignored_auxiliary_subdir(dir: &Path, entry: &walkdir::DirEntry) -> bool {
    if entry.file_type().is_dir() && entry.path() != dir {
        let dn = entry.file_name().to_string_lossy().to_lowercase();
        if is_ignored_aux_dirname(&dn) {
            return true;
        }
    }
    false
}

fn is_strm_file_entry(entry: &walkdir::DirEntry) -> bool {
    entry.file_type().is_file()
        && entry
            .path()
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("strm"))
            .unwrap_or(false)
}

/// Counts surviving main `.strm` files inside `dir` (recursively), stopping once `limit`
/// files are found when `limit` is `Some(max)`. Ignores `trailers/`, `extras/`, and
/// `sample/` subdirectories.
pub fn count_surviving_main_strms_up_to(dir: &Path, limit: Option<usize>) -> usize {
    #[cfg(test)]
    {
        let map =
            COUNT_SURVIVING_CALLS_BY_DIR.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
        *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
    }
    if limit == Some(0) || !dir.exists() {
        return 0;
    }
    let mut count = 0usize;
    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            count += 1;
            if let Some(max) = limit {
                if count >= max {
                    break;
                }
            }
        }
    }
    count
}

/// Counts surviving main `.strm` files inside `dir` (recursively),
/// ignoring `trailers/` subfolder so trailer `.strm` files never block folder GC.
pub fn count_surviving_main_strms(dir: &Path) -> usize {
    count_surviving_main_strms_up_to(dir, None)
}

/// Early-exit check returning `true` on the first surviving main `.strm` file inside `dir`,
/// ignoring `trailers/`, `extras/`, and `sample/` subdirectories.
pub fn has_surviving_main_strm(dir: &Path) -> bool {
    has_any_surviving_main_strm(dir)
}

/// Short-circuits on the first surviving non-auxiliary `.strm` file inside `dir`.
pub fn has_any_surviving_main_strm(dir: &Path) -> bool {
    has_surviving_main_strm_excluding(dir, None)
}

pub(super) fn has_surviving_main_strm_excluding(dir: &Path, exclude_path: Option<&Path>) -> bool {
    if !dir.exists() {
        return false;
    }
    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            if let Some(excluded) = exclude_path {
                if entry.path() == excluded {
                    continue;
                }
            }
            return true;
        }
    }
    false
}

pub(super) fn has_surviving_main_strm_excluding_set(dir: &Path, excluded: &HashSet<&Path>) -> bool {
    if !dir.exists() {
        return false;
    }
    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            if !excluded.is_empty() && excluded.contains(entry.path()) {
                continue;
            }
            return true;
        }
    }
    false
}

pub(super) fn matches_any_paired_stem(fname: &str, stems: &HashSet<String>) -> bool {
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
