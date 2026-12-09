use crate::models::{MetaConflictPolicy, MetaLocalOnlyPolicy, SyncTask};
use crate::strm::file_ext_lower;
use anyhow::Result;
use md5::{Digest, Md5};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

/// Phase 1 Truth-Table Decision for a single Metadata Path while its parent Media is ALIVE
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AliveMetaDecision {
    NoOp,
    DownloadFromCloud,
    OverwriteLocalFromCloud,
    UploadNewToCloud,
    UploadOverwriteToCloud,
    DeleteLocal,
}

/// State inputs for evaluating the Phase 1 Truth Table (`Cloud × Local`) for a single metadata file.
#[derive(Debug, Clone, Copy)]
pub struct AliveMetaInput {
    pub cloud_exists: bool,
    pub local_exists: bool,
    pub same_content: bool,
    pub cloud_mtime: i64,
    pub local_mtime: i64,
    pub cloud_explicitly_deleted_event: bool,
    pub allowed_for_upload: bool,
}

/// Evaluates the exhaustive 5-state Phase 1 Truth Table (`Cloud × Local`)
pub fn evaluate_alive_metadata(task: &SyncTask, input: AliveMetaInput) -> AliveMetaDecision {
    let AliveMetaInput {
        cloud_exists,
        local_exists,
        same_content,
        cloud_mtime,
        local_mtime,
        cloud_explicitly_deleted_event,
        allowed_for_upload,
    } = input;
    match (cloud_exists, local_exists) {
        // State 1: Cloud=No, Local=No
        (false, false) => AliveMetaDecision::NoOp,

        // State 2: Cloud=Yes, Local=No
        (true, false) => {
            if task.download_missing_meta {
                AliveMetaDecision::DownloadFromCloud
            } else {
                AliveMetaDecision::NoOp
            }
        }

        // State 3: Cloud=Yes, Local=Yes (Identical MD5 / Size)
        (true, true) if same_content => AliveMetaDecision::NoOp,

        // State 4: Cloud=Yes, Local=Yes (Different Content -> Conflict Policy B1..B4)
        (true, true) => match task.conflict_policy {
            MetaConflictPolicy::CloudOverwrite => AliveMetaDecision::OverwriteLocalFromCloud,
            MetaConflictPolicy::KeepLocal => AliveMetaDecision::NoOp,
            MetaConflictPolicy::LocalUpload => {
                if allowed_for_upload {
                    AliveMetaDecision::UploadOverwriteToCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
            MetaConflictPolicy::NewerWins => {
                if local_mtime > cloud_mtime {
                    if allowed_for_upload {
                        AliveMetaDecision::UploadOverwriteToCloud
                    } else {
                        AliveMetaDecision::NoOp
                    }
                } else if cloud_mtime > local_mtime {
                    AliveMetaDecision::OverwriteLocalFromCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
        },

        // State 5: Cloud=No, Local=Yes (Local-Only -> Policy C1..C4)
        (false, true) => match task.local_only_policy {
            MetaLocalOnlyPolicy::DeleteLocal => AliveMetaDecision::DeleteLocal,
            MetaLocalOnlyPolicy::KeepLocal => AliveMetaDecision::NoOp,
            MetaLocalOnlyPolicy::KeepUnlessCloudDeleted => {
                if cloud_explicitly_deleted_event {
                    AliveMetaDecision::DeleteLocal
                } else {
                    AliveMetaDecision::NoOp
                }
            }
            MetaLocalOnlyPolicy::UploadToCloud => {
                if cloud_explicitly_deleted_event {
                    // Never re-upload a file that the user just explicitly deleted in Cloud!
                    AliveMetaDecision::DeleteLocal
                } else if allowed_for_upload {
                    AliveMetaDecision::UploadNewToCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
        },
    }
}

pub fn compute_file_md5(path: &Path) -> Result<String> {
    use std::io::{BufReader, Read};
    let file = std::fs::File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Async wrapper around [`compute_file_md5`] that offloads streaming file I/O and MD5 hashing
/// onto Tokio's blocking thread pool.
pub async fn compute_file_md5_async(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || compute_file_md5(&path))
        .await
        .map_err(|e| anyhow::anyhow!("文件 MD5 异步计算任务异常: {}", e))?
}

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

const FOLDER_PUBLIC_FILES: &[&str] = &[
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

const FOLDER_PUBLIC_SUBDIRS: &[&str] = &[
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
/// Ensures deleting `E01` NEVER matches `E010.nfo`, and deleting `钢铁侠` NEVER matches `钢铁侠2.nfo`!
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

fn is_subtitle_file(name: &str) -> bool {
    let ext = file_ext_lower(name);
    SUBTITLE_EXTS.contains(&ext.as_str())
}

#[cfg(test)]
static COUNT_SURVIVING_CALLS_BY_DIR: OnceLock<
    parking_lot::Mutex<std::collections::HashMap<PathBuf, usize>>,
> = OnceLock::new();

#[cfg(test)]
pub(crate) fn test_count_surviving_calls_for_dir(dir: &Path) -> usize {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .get(dir)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_reset_count_surviving_calls_for_dir(dir: &Path) {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(std::collections::HashMap::new()))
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

fn tracked_read_dir(dir: &Path) -> std::io::Result<std::fs::ReadDir> {
    #[cfg(test)]
    {
        let map = READ_DIR_CALLS_BY_DIR.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
        *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
    }
    std::fs::read_dir(dir)
}

fn is_ignored_aux_dirname(name_lower: &str) -> bool {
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

/// Counts surviving main `.strm` files inside `dir` (recursively),
/// strictly ignoring `trailers/` subfolder so trailer `.strm`s never block folder GC!
pub fn count_surviving_main_strms(dir: &Path) -> usize {
    #[cfg(test)]
    {
        let map = COUNT_SURVIVING_CALLS_BY_DIR
            .get_or_init(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
        *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
    }
    if !dir.exists() {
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
        }
    }
    count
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

fn has_surviving_main_strm_excluding(dir: &Path, exclude_path: Option<&Path>) -> bool {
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

fn has_surviving_main_strm_excluding_set(dir: &Path, excluded: &HashSet<&Path>) -> bool {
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

fn matches_any_paired_stem(fname: &str, stems: &HashSet<String>) -> bool {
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

/// Executes **5-Tier Paired Orphan Metadata GC** after a `.strm` at `deleted_strm_path` has been removed!
/// Returns list of deleted metadata/folder paths.
pub fn gc_after_strm_deleted(
    strm_root: &Path,
    deleted_strm_path: &Path,
    protect_subtitles: bool,
    clean_empty_folders: bool,
    dry_run: bool,
) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    let mut removed_set: HashSet<PathBuf> = HashSet::new();
    let Some(parent_dir) = deleted_strm_path.parent() else {
        return Ok(removed);
    };
    if !parent_dir.exists() {
        return Ok(removed);
    }
    let Some(stem) = deleted_strm_path.file_stem().and_then(|s| s.to_str()) else {
        return Ok(removed);
    };

    // Collect current entries in `parent_dir` (single read_dir scan)
    let mut surviving_strms_in_dir: Vec<String> = Vec::new();
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    let mut non_ignored_subdirs: Vec<PathBuf> = Vec::new();
    for entry in tracked_read_dir(parent_dir)? {
        let entry = entry?;
        let p = entry.path();
        if p == deleted_strm_path {
            continue;
        }
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        let fname = entry.file_name().to_string_lossy().to_string();
        if !is_dir
            && p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false)
        {
            if let Some(st) = p.file_stem().and_then(|s| s.to_str()) {
                surviving_strms_in_dir.push(st.to_string());
            }
        } else if is_dir && !is_ignored_aux_dirname(&fname.to_lowercase()) {
            non_ignored_subdirs.push(p.clone());
        }
        entries.push((p, fname, is_dir));
    }

    // If an identical-stem `.strm` somehow still exists, stop immediately
    if surviving_strms_in_dir.iter().any(|s| s == stem) {
        return Ok(removed);
    }

    // -------- Tier 1: Version-Specific Stem Paired Metadata --------
    for (p, fname, _) in &entries {
        if is_paired_to_stem(fname, stem) {
            if protect_subtitles && is_subtitle_file(fname) {
                continue;
            }
            remove_path(p, dry_run)?;
            if removed_set.insert(p.clone()) {
                removed.push(p.clone());
            }
        }
    }

    // -------- Tier 3: Multi-Version Episode/Movie Shared Prefix Metadata --------
    if let Some(shared_prefix) = extract_shared_episode_or_base_prefix(stem) {
        let any_sibling_version_alive = surviving_strms_in_dir.iter().any(|other_stem| {
            other_stem == &shared_prefix
                || extract_shared_episode_or_base_prefix(other_stem).as_deref()
                    == Some(shared_prefix.as_str())
        });
        if !any_sibling_version_alive {
            for (p, fname, _) in &entries {
                if removed_set.contains(p) || (!dry_run && !p.exists()) {
                    continue;
                }
                if is_paired_to_stem(fname, &shared_prefix) {
                    if protect_subtitles && is_subtitle_file(fname) {
                        continue;
                    }
                    remove_path(p, dry_run)?;
                    if removed_set.insert(p.clone()) {
                        removed.push(p.clone());
                    }
                }
            }
        }
    }

    // -------- Tier 4 & Tier 5: Season / Movie / Show-Root Public Assets --------
    let dry_run_excluded = if dry_run {
        Some(deleted_strm_path)
    } else {
        None
    };
    let has_surviving_in_parent = !surviving_strms_in_dir.is_empty()
        || non_ignored_subdirs
            .iter()
            .any(|sd| has_surviving_main_strm_excluding(sd, dry_run_excluded));

    if !has_surviving_in_parent && parent_dir != strm_root && parent_dir.starts_with(strm_root) {
        clean_folder_public_assets_from_entries(
            parent_dir,
            &entries,
            protect_subtitles,
            clean_empty_folders,
            dry_run,
            &mut removed,
            &mut removed_set,
        )?;

        // Check Tier 5 Show Root (Grandparent directory, e.g. `/Media/Anime/凡人修仙传` when `Season 1` just emptied!)
        if let Some(show_root) = parent_dir.parent() {
            if show_root != strm_root && show_root.starts_with(strm_root) && show_root.exists() {
                // Clean `seasonXX-*` artwork in show_root if `Season X` emptied
                if let Some(season_num) = parse_season_number(parent_dir) {
                    let s_prefix_a = format!("season{:02}-", season_num);
                    let s_prefix_b = format!("season{}-", season_num);
                    if let Ok(rd) = tracked_read_dir(show_root) {
                        for e in rd.flatten() {
                            let sp = e.path();
                            let sn = e.file_name().to_string_lossy().to_lowercase();
                            if sn.starts_with(&s_prefix_a) || sn.starts_with(&s_prefix_b) {
                                remove_path(&sp, dry_run)?;
                                if removed_set.insert(sp.clone()) {
                                    removed.push(sp);
                                }
                            }
                        }
                    }
                }

                if !has_surviving_main_strm_excluding(show_root, dry_run_excluded) {
                    clean_folder_public_assets_dedup(
                        show_root,
                        protect_subtitles,
                        clean_empty_folders,
                        dry_run,
                        &mut removed,
                        &mut removed_set,
                    )?;
                }
            }
        }
    }

    Ok(removed)
}

/// Directory-grouped batch **5-Tier Paired Orphan Metadata GC** for bulk `.strm` deletions.
/// Reads each affected `parent_dir` once and evaluates Tier 1 through Tier 5 per unique
/// directory and `show_root`, avoiding repeated directory scans and recursive walks.
pub fn gc_after_strms_deleted_batch(
    strm_root: &Path,
    deleted_strm_paths: &[PathBuf],
    protect_subtitles: bool,
    clean_empty_folders: bool,
    dry_run: bool,
) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    if deleted_strm_paths.is_empty() {
        return Ok(removed);
    }

    let mut removed_set: HashSet<PathBuf> = HashSet::new();
    let dry_run_excluded_set: HashSet<&Path> = if dry_run {
        deleted_strm_paths.iter().map(PathBuf::as_path).collect()
    } else {
        HashSet::new()
    };

    // Group deleted `.strm` paths by `parent_dir`
    let mut by_parent: HashMap<PathBuf, Vec<&Path>> = HashMap::new();
    for p in deleted_strm_paths {
        if let Some(parent_dir) = p.parent() {
            by_parent
                .entry(parent_dir.to_path_buf())
                .or_default()
                .push(p.as_path());
        }
    }

    // Process deeper directories first so emptied child dirs are removed before checking parents
    let mut grouped_dirs: Vec<(PathBuf, Vec<&Path>)> = by_parent.into_iter().collect();
    grouped_dirs.sort_by(|a, b| {
        b.0.components()
            .count()
            .cmp(&a.0.components().count())
            .then_with(|| a.0.cmp(&b.0))
    });

    // Track unique Tier 5 show_roots and any emptied season numbers per show_root
    let mut affected_show_roots: BTreeMap<PathBuf, BTreeSet<u32>> = BTreeMap::new();

    for (parent_dir, deleted_in_dir) in grouped_dirs {
        if !parent_dir.exists() {
            continue;
        }
        let deleted_paths_in_dir: HashSet<&Path> = deleted_in_dir.iter().copied().collect();

        // Single read_dir scan for this `parent_dir`
        let mut surviving_strms_in_dir: HashSet<String> = HashSet::new();
        let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
        let mut non_ignored_subdirs: Vec<PathBuf> = Vec::new();
        for entry in tracked_read_dir(&parent_dir)? {
            let entry = entry?;
            let p = entry.path();
            if deleted_paths_in_dir.contains(p.as_path()) {
                continue;
            }
            let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            let fname = entry.file_name().to_string_lossy().to_string();
            if !is_dir
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("strm"))
                    .unwrap_or(false)
            {
                if let Some(st) = p.file_stem().and_then(|s| s.to_str()) {
                    surviving_strms_in_dir.insert(st.to_string());
                }
            } else if is_dir && !is_ignored_aux_dirname(&fname.to_lowercase()) {
                non_ignored_subdirs.push(p.clone());
            }
            entries.push((p, fname, is_dir));
        }

        // Collect unique stems of deleted `.strm` files whose identical stem is not still alive
        let mut active_stems: HashSet<String> = HashSet::new();
        for p in &deleted_in_dir {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if !surviving_strms_in_dir.contains(stem) {
                    active_stems.insert(stem.to_string());
                }
            }
        }
        if active_stems.is_empty() {
            continue;
        }

        // -------- Tier 1: Version-Specific Stem Paired Metadata --------
        for (p, fname, _) in &entries {
            if matches_any_paired_stem(fname, &active_stems) {
                if protect_subtitles && is_subtitle_file(fname) {
                    continue;
                }
                remove_path(p, dry_run)?;
                if removed_set.insert(p.clone()) {
                    removed.push(p.clone());
                }
            }
        }

        // -------- Tier 3: Multi-Version Episode/Movie Shared Prefix Metadata --------
        let mut surviving_shared_prefixes: HashSet<String> = HashSet::new();
        for s in &surviving_strms_in_dir {
            if let Some(pref) = extract_shared_episode_or_base_prefix(s) {
                surviving_shared_prefixes.insert(pref);
            }
        }
        let mut orphan_shared_prefixes: HashSet<String> = HashSet::new();
        for stem in &active_stems {
            if let Some(shared_prefix) = extract_shared_episode_or_base_prefix(stem) {
                let any_sibling_version_alive = surviving_strms_in_dir.contains(&shared_prefix)
                    || surviving_shared_prefixes.contains(&shared_prefix);
                if !any_sibling_version_alive {
                    orphan_shared_prefixes.insert(shared_prefix);
                }
            }
        }
        if !orphan_shared_prefixes.is_empty() {
            for (p, fname, _) in &entries {
                if removed_set.contains(p) || (!dry_run && !p.exists()) {
                    continue;
                }
                if matches_any_paired_stem(fname, &orphan_shared_prefixes) {
                    if protect_subtitles && is_subtitle_file(fname) {
                        continue;
                    }
                    remove_path(p, dry_run)?;
                    if removed_set.insert(p.clone()) {
                        removed.push(p.clone());
                    }
                }
            }
        }

        // -------- Tier 4: Season / Movie Folder Public Assets --------
        let has_surviving_in_parent = !surviving_strms_in_dir.is_empty()
            || non_ignored_subdirs
                .iter()
                .any(|sd| has_surviving_main_strm_excluding_set(sd, &dry_run_excluded_set));

        if !has_surviving_in_parent
            && parent_dir.as_path() != strm_root
            && parent_dir.starts_with(strm_root)
        {
            clean_folder_public_assets_from_entries(
                &parent_dir,
                &entries,
                protect_subtitles,
                clean_empty_folders,
                dry_run,
                &mut removed,
                &mut removed_set,
            )?;

            if let Some(show_root) = parent_dir.parent() {
                if show_root != strm_root && show_root.starts_with(strm_root) && show_root.exists()
                {
                    let seasons = affected_show_roots
                        .entry(show_root.to_path_buf())
                        .or_default();
                    if let Some(season_num) = parse_season_number(&parent_dir) {
                        seasons.insert(season_num);
                    }
                }
            }
        }
    }

    // -------- Tier 5: Show-Root Public Assets (evaluated once per unique show_root) --------
    for (show_root, emptied_seasons) in affected_show_roots {
        if !show_root.exists() {
            continue;
        }
        if !emptied_seasons.is_empty() {
            let prefixes: Vec<String> = emptied_seasons
                .iter()
                .flat_map(|&num| [format!("season{:02}-", num), format!("season{}-", num)])
                .collect();
            if let Ok(rd) = tracked_read_dir(&show_root) {
                for e in rd.flatten() {
                    let sp = e.path();
                    if removed_set.contains(&sp) {
                        continue;
                    }
                    let sn = e.file_name().to_string_lossy().to_lowercase();
                    if prefixes.iter().any(|pref| sn.starts_with(pref)) {
                        remove_path(&sp, dry_run)?;
                        if removed_set.insert(sp.clone()) {
                            removed.push(sp);
                        }
                    }
                }
            }
        }

        if !has_surviving_main_strm_excluding_set(&show_root, &dry_run_excluded_set) {
            clean_folder_public_assets_dedup(
                &show_root,
                protect_subtitles,
                clean_empty_folders,
                dry_run,
                &mut removed,
                &mut removed_set,
            )?;
        }
    }

    Ok(removed)
}

/// Async wrapper around [`gc_after_strms_deleted_batch`] that offloads paired orphan GC
/// directory scans and deletions onto Tokio's blocking thread pool.
pub async fn gc_after_strms_deleted_batch_async(
    strm_root: PathBuf,
    deleted_strm_paths: Vec<PathBuf>,
    protect_subtitles: bool,
    clean_empty_folders: bool,
    dry_run: bool,
) -> Result<Vec<PathBuf>> {
    if deleted_strm_paths.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || {
        gc_after_strms_deleted_batch(
            &strm_root,
            &deleted_strm_paths,
            protect_subtitles,
            clean_empty_folders,
            dry_run,
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!("批量孤儿元数据 GC 异步任务异常: {}", e))?
}

#[derive(Debug, Clone, Default)]
pub struct SmartFolderDeleteResult {
    pub used_direct_fastpath: bool,
    pub deleted_strm_count: usize,
    pub deleted_meta_count: usize,
    pub spared_unmanaged_count: usize,
}

/// **Smart Whole-Folder Direct Delete** (Answering the user's folder deletion optimization!):
/// Inspects the local subtree in <1ms:
/// - If `direct_fastpath` is enabled AND no unmanaged user files (like real `.mkv` videos) or protected subtitles exist inside,
///   executes a single `remove_dir_all(target_folder)` (`O(1)` directory deletion + single downstream folder event)!
/// - Otherwise safely sweeps managed `.strm` & metadata files while preserving unmanaged/protected files!
pub fn smart_delete_local_folder_subtree(
    strm_root: &Path,
    target_folder: &Path,
    managed_meta_exts: &HashSet<String>,
    protect_subtitles: bool,
    allow_fastpath: bool,
    dry_run: bool,
) -> Result<SmartFolderDeleteResult> {
    let mut res = SmartFolderDeleteResult::default();
    if !target_folder.exists() || !target_folder.starts_with(strm_root) {
        return Ok(res);
    }

    let is_root_itself = target_folder == strm_root;
    let mut strm_files = Vec::new();
    let mut managed_meta_files = Vec::new();
    let mut unmanaged_files = Vec::new();

    for entry in WalkDir::new(target_folder).into_iter().flatten() {
        let p = entry.path();
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let lower = fname.to_lowercase();
        let ext = file_ext_lower(&fname);

        if ext == ".strm" {
            strm_files.push(p.to_path_buf());
        } else if protect_subtitles && is_subtitle_file(&fname) {
            unmanaged_files.push(p.to_path_buf());
        } else if managed_meta_exts.contains(&ext)
            || is_stream_tech_cache(&fname)
            || FOLDER_PUBLIC_FILES.contains(&lower.as_str())
            || p.ancestors().any(|a| {
                a != target_folder
                    && a.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| FOLDER_PUBLIC_SUBDIRS.contains(&n.to_lowercase().as_str()))
                        .unwrap_or(false)
            })
        {
            managed_meta_files.push(p.to_path_buf());
        } else {
            // e.g. User placed a real 4GB `.mkv` video or `.keep` file locally inside STRM folder!
            unmanaged_files.push(p.to_path_buf());
        }
    }

    res.deleted_strm_count = strm_files.len();
    res.deleted_meta_count = managed_meta_files.len();
    res.spared_unmanaged_count = unmanaged_files.len();

    if allow_fastpath && !is_root_itself && unmanaged_files.is_empty() {
        res.used_direct_fastpath = true;
        if !dry_run {
            std::fs::remove_dir_all(target_folder)?;
            // Also check Tier 5 Show Root parent if `target_folder` was a Season directory!
            if let Some(show_root) = target_folder.parent() {
                if show_root != strm_root
                    && show_root.starts_with(strm_root)
                    && !has_surviving_main_strm(show_root)
                {
                    let mut extra = Vec::new();
                    let _ = clean_folder_public_assets(
                        show_root,
                        protect_subtitles,
                        true,
                        false,
                        &mut extra,
                    );
                    res.deleted_meta_count += extra.len();
                }
            }
        }
        return Ok(res);
    }

    // Safe selective sweep fallback (preserves unmanaged / protected files!)
    if !dry_run {
        for p in strm_files.iter().chain(managed_meta_files.iter()) {
            let _ = std::fs::remove_file(p);
        }
        // Prune empty subdirectories bottom-up
        let mut dirs: Vec<PathBuf> = WalkDir::new(target_folder)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_dir() && e.path() != strm_root)
            .map(|e| e.path().to_path_buf())
            .collect();
        dirs.sort_by_key(|b| std::cmp::Reverse(b.components().count()));
        for d in dirs {
            if let Ok(mut rd) = std::fs::read_dir(&d) {
                if rd.next().is_none() {
                    let _ = std::fs::remove_dir(&d);
                }
            }
        }
    }
    Ok(res)
}

/// Async wrapper around [`smart_delete_local_folder_subtree`] that offloads WalkDir subtree
/// inspection and deletion onto Tokio's blocking thread pool.
pub async fn smart_delete_local_folder_subtree_async(
    strm_root: PathBuf,
    target_folder: PathBuf,
    managed_meta_exts: HashSet<String>,
    protect_subtitles: bool,
    allow_fastpath: bool,
    dry_run: bool,
) -> Result<SmartFolderDeleteResult> {
    tokio::task::spawn_blocking(move || {
        smart_delete_local_folder_subtree(
            &strm_root,
            &target_folder,
            &managed_meta_exts,
            protect_subtitles,
            allow_fastpath,
            dry_run,
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!("本地目录智能删除异步任务异常: {}", e))?
}

fn clean_folder_public_assets_from_entries(
    folder: &Path,
    entries: &[(PathBuf, String, bool)],
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    for (p, fname, is_dir) in entries {
        if removed_set.contains(p) || (!dry_run && !p.exists()) {
            continue;
        }
        let name_lower = fname.to_lowercase();
        if *is_dir {
            if FOLDER_PUBLIC_SUBDIRS.contains(&name_lower.as_str()) {
                remove_path(p, dry_run)?;
                if removed_set.insert(p.clone()) {
                    removed.push(p.clone());
                }
            }
        } else {
            if protect_subtitles && is_subtitle_file(&name_lower) {
                continue;
            }
            if FOLDER_PUBLIC_FILES.contains(&name_lower.as_str())
                || name_lower.starts_with("season")
                || name_lower.ends_with(".nfo")
                || name_lower.ends_with("-mediainfo.json")
                || name_lower.ends_with(".bif")
            {
                remove_path(p, dry_run)?;
                if removed_set.insert(p.clone()) {
                    removed.push(p.clone());
                }
            }
        }
    }

    if clean_empty_folder && !dry_run && std::fs::remove_dir(folder).is_ok() {
        let folder_buf = folder.to_path_buf();
        if removed_set.insert(folder_buf.clone()) {
            removed.push(folder_buf);
        }
    }
    Ok(())
}

fn clean_folder_public_assets_dedup(
    folder: &Path,
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    for entry in tracked_read_dir(folder)? {
        let entry = entry?;
        let p = entry.path();
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        let fname = entry.file_name().to_string_lossy().to_string();
        entries.push((p, fname, is_dir));
    }
    clean_folder_public_assets_from_entries(
        folder,
        &entries,
        protect_subtitles,
        clean_empty_folder,
        dry_run,
        removed,
        removed_set,
    )
}

fn clean_folder_public_assets(
    folder: &Path,
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
) -> Result<()> {
    let mut removed_set: HashSet<PathBuf> = removed.iter().cloned().collect();
    clean_folder_public_assets_dedup(
        folder,
        protect_subtitles,
        clean_empty_folder,
        dry_run,
        removed,
        &mut removed_set,
    )
}

fn parse_season_number(dir: &Path) -> Option<u32> {
    static S_RE: OnceLock<Regex> = OnceLock::new();
    let re = S_RE.get_or_init(|| Regex::new(r"(?i)^season\s*(\d+)$|^s(\d+)$").unwrap());
    let name = dir.file_name()?.to_str()?;
    let caps = re.captures(name.trim())?;
    caps.get(1)
        .or_else(|| caps.get(2))?
        .as_str()
        .parse::<u32>()
        .ok()
}

fn remove_path(p: &Path, dry_run: bool) -> Result<()> {
    if dry_run || !p.exists() {
        return Ok(());
    }
    if p.is_dir() {
        std::fs::remove_dir_all(p)?;
    } else {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_strict_stem_boundary_prevents_e010_and_sequel_false_positives() {
        assert!(is_paired_to_stem(
            "凡人 S01E01 - 1080p.nfo",
            "凡人 S01E01 - 1080p"
        ));
        assert!(is_paired_to_stem(
            "凡人 S01E01 - 1080p.zh-CN.ass",
            "凡人 S01E01 - 1080p"
        ));
        assert!(is_paired_to_stem(
            "凡人 S01E01 - 1080p-thumb.jpg",
            "凡人 S01E01 - 1080p"
        ));
        assert!(is_paired_to_stem(
            "凡人 S01E01 - 1080p-mediainfo.json",
            "凡人 S01E01 - 1080p"
        ));
        // Must NEVER match E010 when stem is E01, or Iron Man 2 when stem is Iron Man!
        assert!(!is_paired_to_stem("凡人 S01E010.nfo", "凡人 S01E01"));
        assert!(!is_paired_to_stem("钢铁侠2.nfo", "钢铁侠"));
        // Must NEVER match 2160p when stem is 1080p!
        assert!(!is_paired_to_stem(
            "凡人 S01E01 - 2160p.nfo",
            "凡人 S01E01 - 1080p"
        ));
    }

    #[test]
    fn test_five_tier_multi_version_and_show_root_cascade_gc() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let show = root.join("孤独摇滚");
        let s1 = show.join("Season 1");
        std::fs::create_dir_all(&s1).unwrap();

        // Show & Season public metadata
        std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
        std::fs::write(show.join("poster.jpg"), b"img").unwrap();
        std::fs::write(show.join("season01-poster.jpg"), b"s1img").unwrap();
        std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
        std::fs::write(s1.join("poster.jpg"), b"s1p").unwrap();

        // Multi-version S01E01: 1080p + 2160p + shared S01E01-thumb.jpg
        let v1080 = s1.join("孤独摇滚 - S01E01 - 1080p.strm");
        let v2160 = s1.join("孤独摇滚 - S01E01 - 2160p.strm");
        std::fs::write(&v1080, b"url1").unwrap();
        std::fs::write(&v2160, b"url2").unwrap();
        std::fs::write(s1.join("孤独摇滚 - S01E01 - 1080p.nfo"), b"n1").unwrap();
        std::fs::write(s1.join("孤独摇滚 - S01E01 - 1080p-mediainfo.json"), b"m1").unwrap();
        std::fs::write(s1.join("孤独摇滚 - S01E01 - 2160p.nfo"), b"n2").unwrap();
        std::fs::write(s1.join("孤独摇滚 - S01E01-thumb.jpg"), b"shared").unwrap();

        // Step A: Delete ONLY 1080p -> 1080p paired files deleted, 2160p + shared thumb + season/show kept!
        std::fs::remove_file(&v1080).unwrap();
        gc_after_strm_deleted(root, &v1080, false, true, false).unwrap();
        assert!(!s1.join("孤独摇滚 - S01E01 - 1080p.nfo").exists());
        assert!(!s1.join("孤独摇滚 - S01E01 - 1080p-mediainfo.json").exists());
        assert!(s1.join("孤独摇滚 - S01E01 - 2160p.nfo").exists());
        assert!(s1.join("孤独摇滚 - S01E01-thumb.jpg").exists());
        assert!(s1.join("season.nfo").exists());
        assert!(show.join("tvshow.nfo").exists());

        // Step B: Delete remaining 2160p -> All 5 tiers cascade cleanly, removing Season 1 & Show Root!
        std::fs::remove_file(&v2160).unwrap();
        gc_after_strm_deleted(root, &v2160, false, true, false).unwrap();
        assert!(!s1.exists());
        assert!(!show.exists());
    }

    #[test]
    fn test_smart_whole_folder_fastpath_vs_protected_file_fallback() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let exts: HashSet<String> = [".nfo", ".jpg", ".ass"]
            .into_iter()
            .map(String::from)
            .collect();

        // Case 1: Pure STRM + metadata folder -> Direct `remove_dir_all` fastpath!
        let show_a = root.join("ShowA");
        std::fs::create_dir_all(show_a.join("Season 1")).unwrap();
        std::fs::write(show_a.join("tvshow.nfo"), b"x").unwrap();
        std::fs::write(show_a.join("Season 1/E01.strm"), b"u").unwrap();
        std::fs::write(show_a.join("Season 1/E01.nfo"), b"n").unwrap();

        let r1 =
            smart_delete_local_folder_subtree(root, &show_a, &exts, false, true, false).unwrap();
        assert!(r1.used_direct_fastpath);
        assert_eq!(r1.deleted_strm_count, 1);
        assert!(!show_a.exists());

        // Case 2: Folder contains protected `.ass` subtitle -> Safe fallback keeps `.ass`, deletes `.strm` & `.nfo`!
        let show_b = root.join("ShowB");
        std::fs::create_dir_all(&show_b).unwrap();
        std::fs::write(show_b.join("E01.strm"), b"u").unwrap();
        std::fs::write(show_b.join("E01.nfo"), b"n").unwrap();
        std::fs::write(show_b.join("E01.ass"), b"hand-timed-sub").unwrap();

        let r2 =
            smart_delete_local_folder_subtree(root, &show_b, &exts, true, true, false).unwrap();
        assert!(!r2.used_direct_fastpath);
        assert!(!show_b.join("E01.strm").exists());
        assert!(!show_b.join("E01.nfo").exists());
        assert!(show_b.join("E01.ass").exists());
    }

    #[test]
    fn test_compute_file_md5_streaming_matches_in_memory_digest() {
        let tmp = tempdir().unwrap();

        // Empty file
        let empty = tmp.path().join("empty.bin");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            compute_file_md5(&empty).unwrap(),
            "d41d8cd98f00b204e9800998ecf8427e"
        );

        // Small file
        let small = tmp.path().join("small.txt");
        std::fs::write(&small, b"hello world").unwrap();
        assert_eq!(
            compute_file_md5(&small).unwrap(),
            "5eb63bbbe01eeed093cb22bb8f5acdc3"
        );

        // Multi-chunk file (> 64 KiB buffer)
        let large = tmp.path().join("large.bin");
        let payload: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&large, &payload).unwrap();
        let expected = format!("{:x}", Md5::digest(&payload));
        assert_eq!(compute_file_md5(&large).unwrap(), expected);
    }

    #[test]
    fn test_has_surviving_main_strm_ignores_auxiliary_dirs_and_gc_uses_it() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();

        assert!(!has_surviving_main_strm(&root.join("nonexistent")));
        assert!(!has_surviving_main_strm(root));

        // Auxiliary directories (trailers/extras/sample) must be ignored
        std::fs::create_dir_all(root.join("Show/trailers")).unwrap();
        std::fs::create_dir_all(root.join("Show/extras")).unwrap();
        std::fs::create_dir_all(root.join("Show/sample")).unwrap();
        std::fs::write(root.join("Show/trailers/t1.strm"), b"u").unwrap();
        std::fs::write(root.join("Show/extras/e1.strm"), b"u").unwrap();
        std::fs::write(root.join("Show/sample/s1.strm"), b"u").unwrap();
        assert!(!has_surviving_main_strm(&root.join("Show")));

        // Real main STRM triggers immediate true
        let s1 = root.join("Show/Season 1");
        std::fs::create_dir_all(&s1).unwrap();
        let ep1 = s1.join("E01.strm");
        std::fs::write(&ep1, b"u").unwrap();
        assert!(has_surviving_main_strm(&root.join("Show")));
        assert!(!has_surviving_main_strm_excluding(
            &root.join("Show"),
            Some(&ep1)
        ));

        // Verify gc_after_strm_deleted uses has_surviving_main_strm (0 count_surviving_main_strms calls)
        test_reset_count_surviving_calls_for_dir(&s1);
        test_reset_count_surviving_calls_for_dir(&root.join("Show"));
        std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
        // Dry-run still sees folder would become empty without deleting files
        let dry_removed = gc_after_strm_deleted(root, &ep1, false, true, true).unwrap();
        assert!(dry_removed.iter().any(|p| p.ends_with("season.nfo")));
        assert!(s1.join("season.nfo").exists());
        assert_eq!(test_count_surviving_calls_for_dir(&s1), 0);
        assert_eq!(test_count_surviving_calls_for_dir(&root.join("Show")), 0);
    }

    #[test]
    fn test_batch_gc_200_strms_matches_sequential_and_scans_dir_once() {
        fn populate_season(root: &Path, include_surviving_ep: bool) -> (PathBuf, Vec<PathBuf>) {
            let show = root.join("BigShow");
            let s1 = show.join("Season 1");
            std::fs::create_dir_all(&s1).unwrap();
            std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
            std::fs::write(show.join("poster.jpg"), b"show-poster").unwrap();
            std::fs::write(show.join("season01-poster.jpg"), b"s1-poster").unwrap();
            std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
            std::fs::write(s1.join("poster.jpg"), b"s1-local").unwrap();

            let mut strm_paths = Vec::with_capacity(200);
            for i in 1..=200 {
                let stem = format!("BigShow - S01E{:03} - 1080p", i);
                let sp = s1.join(format!("{}.strm", stem));
                std::fs::write(&sp, b"url").unwrap();
                std::fs::write(s1.join(format!("{}.nfo", stem)), b"nfo").unwrap();
                std::fs::write(s1.join(format!("{}-thumb.jpg", stem)), b"thumb").unwrap();
                std::fs::write(s1.join(format!("{}.zh.ass", stem)), b"sub").unwrap();
                std::fs::write(
                    s1.join(format!("BigShow - S01E{:03}-poster.jpg", i)),
                    b"shared",
                )
                .unwrap();
                strm_paths.push(sp);
            }
            if include_surviving_ep {
                let keep_stem = "BigShow - S01E201 - 1080p";
                std::fs::write(s1.join(format!("{}.strm", keep_stem)), b"keep").unwrap();
                std::fs::write(s1.join(format!("{}.nfo", keep_stem)), b"keep-nfo").unwrap();
            }
            (s1, strm_paths)
        }

        // Case A: 200 deleted `.strm` files with 1 surviving episode in the same folder
        let seq_tmp = tempdir().unwrap();
        let batch_tmp = tempdir().unwrap();
        let (seq_s1, seq_strms) = populate_season(seq_tmp.path(), true);
        let (batch_s1, batch_strms) = populate_season(batch_tmp.path(), true);

        for sp in &seq_strms {
            std::fs::remove_file(sp).unwrap();
        }
        for sp in &batch_strms {
            std::fs::remove_file(sp).unwrap();
        }

        test_reset_read_dir_calls_for_dir(&seq_s1);
        test_reset_read_dir_calls_for_dir(&batch_s1);

        let mut seq_removed_rel: BTreeSet<PathBuf> = BTreeSet::new();
        for sp in &seq_strms {
            for p in gc_after_strm_deleted(seq_tmp.path(), sp, false, true, false).unwrap() {
                seq_removed_rel.insert(p.strip_prefix(seq_tmp.path()).unwrap().to_path_buf());
            }
        }
        let batch_removed =
            gc_after_strms_deleted_batch(batch_tmp.path(), &batch_strms, false, true, false)
                .unwrap();
        let batch_removed_rel: BTreeSet<PathBuf> = batch_removed
            .iter()
            .map(|p| p.strip_prefix(batch_tmp.path()).unwrap().to_path_buf())
            .collect();

        assert_eq!(batch_removed_rel, seq_removed_rel);
        assert_eq!(batch_removed_rel.len(), 200 * 4);
        assert_eq!(test_read_dir_calls_for_dir(&seq_s1), 200);
        assert_eq!(test_read_dir_calls_for_dir(&batch_s1), 1);
        assert!(batch_s1.join("BigShow - S01E201 - 1080p.nfo").exists());
        assert!(batch_s1.join("season.nfo").exists());

        // Case B: All 200 `.strm` files deleted -> empties Season 1 and cascades to Show Root
        let seq_tmp2 = tempdir().unwrap();
        let batch_tmp2 = tempdir().unwrap();
        let (_seq_s1_2, seq_strms2) = populate_season(seq_tmp2.path(), false);
        let (batch_s1_2, batch_strms2) = populate_season(batch_tmp2.path(), false);

        for sp in &seq_strms2 {
            std::fs::remove_file(sp).unwrap();
        }
        for sp in &batch_strms2 {
            std::fs::remove_file(sp).unwrap();
        }

        test_reset_read_dir_calls_for_dir(&batch_s1_2);
        let mut seq_removed_rel2: BTreeSet<PathBuf> = BTreeSet::new();
        for sp in &seq_strms2 {
            for p in gc_after_strm_deleted(seq_tmp2.path(), sp, false, true, false).unwrap() {
                seq_removed_rel2.insert(p.strip_prefix(seq_tmp2.path()).unwrap().to_path_buf());
            }
        }
        let batch_removed2 =
            gc_after_strms_deleted_batch(batch_tmp2.path(), &batch_strms2, false, true, false)
                .unwrap();
        let batch_removed_rel2: BTreeSet<PathBuf> = batch_removed2
            .iter()
            .map(|p| p.strip_prefix(batch_tmp2.path()).unwrap().to_path_buf())
            .collect();

        assert_eq!(batch_removed_rel2, seq_removed_rel2);
        assert_eq!(test_read_dir_calls_for_dir(&batch_s1_2), 1);
        assert!(!batch_tmp2.path().join("BigShow").exists());
    }

    #[test]
    fn test_gc_after_strm_deleted_regression_multiversion_subtitles_dry_run_and_show_cascade() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let show = root.join("CascadeShow");
        let s1 = show.join("Season 1");
        let s2 = show.join("Season 2");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&s2).unwrap();

        // Show-level and season-level metadata
        std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
        std::fs::write(show.join("season01-poster.jpg"), b"s1p").unwrap();
        std::fs::write(show.join("season02-poster.jpg"), b"s2p").unwrap();
        std::fs::write(s1.join("season.nfo"), b"<s1/>").unwrap();
        std::fs::write(s2.join("season.nfo"), b"<s2/>").unwrap();

        // Season 1: Multi-version E01 (1080p + 2160p) + protected subtitle + E010 false-positive guard
        let e01_1080 = s1.join("CascadeShow - S01E01 - 1080p.strm");
        let e01_2160 = s1.join("CascadeShow - S01E01 - 2160p.strm");
        std::fs::write(&e01_1080, b"u1").unwrap();
        std::fs::write(&e01_2160, b"u2").unwrap();
        std::fs::write(s1.join("CascadeShow - S01E01 - 1080p.nfo"), b"n1").unwrap();
        std::fs::write(s1.join("CascadeShow - S01E01 - 1080p.zh.ass"), b"sub1").unwrap();
        std::fs::write(s1.join("CascadeShow - S01E01 - 2160p.nfo"), b"n2").unwrap();
        std::fs::write(s1.join("CascadeShow - S01E01-thumb.jpg"), b"shared").unwrap();

        // Season 2: One surviving episode
        let s2_e01 = s2.join("CascadeShow - S02E01.strm");
        std::fs::write(&s2_e01, b"u3").unwrap();
        std::fs::write(s2.join("CascadeShow - S02E01.nfo"), b"n3").unwrap();
        assert!(has_any_surviving_main_strm(&show));

        // 1. dry_run = true on 1080p: reports paired files without deleting anything on disk
        let dry_list = gc_after_strm_deleted(root, &e01_1080, true, true, true).unwrap();
        assert!(dry_list
            .iter()
            .any(|p| p.ends_with("CascadeShow - S01E01 - 1080p.nfo")));
        assert!(!dry_list
            .iter()
            .any(|p| p.ends_with("CascadeShow - S01E01 - 1080p.zh.ass")));
        assert!(!dry_list
            .iter()
            .any(|p| p.ends_with("CascadeShow - S01E01-thumb.jpg")));
        assert!(s1.join("CascadeShow - S01E01 - 1080p.nfo").exists());

        // 2. Delete 1080p with protect_subtitles = true -> subtitle kept, 2160p & shared thumb kept
        std::fs::remove_file(&e01_1080).unwrap();
        gc_after_strm_deleted(root, &e01_1080, true, true, false).unwrap();
        assert!(!s1.join("CascadeShow - S01E01 - 1080p.nfo").exists());
        assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
        assert!(s1.join("CascadeShow - S01E01 - 2160p.nfo").exists());
        assert!(s1.join("CascadeShow - S01E01-thumb.jpg").exists());

        // 3. Delete 2160p with protect_subtitles = true -> Season 1 empties, shared thumb + season.nfo +
        //    season01-poster.jpg removed, protected subtitle preserved (so s1 dir stays), and
        //    Show tvshow.nfo & Season 2 stay intact!
        std::fs::remove_file(&e01_2160).unwrap();
        gc_after_strm_deleted(root, &e01_2160, true, true, false).unwrap();
        assert!(!s1.join("CascadeShow - S01E01 - 2160p.nfo").exists());
        assert!(!s1.join("CascadeShow - S01E01-thumb.jpg").exists());
        assert!(!s1.join("season.nfo").exists());
        assert!(!show.join("season01-poster.jpg").exists());
        assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
        assert!(show.join("tvshow.nfo").exists());
        assert!(show.join("season02-poster.jpg").exists());
        assert!(s2.join("CascadeShow - S02E01.nfo").exists());

        // 4. Delete Season 2 episode -> show_root cascades (tvshow.nfo & season02-poster removed,
        //    s2 removed, show stays only because protected subtitle inside s1 remains)
        std::fs::remove_file(&s2_e01).unwrap();
        gc_after_strm_deleted(root, &s2_e01, true, true, false).unwrap();
        assert!(!s2.exists());
        assert!(!show.join("season02-poster.jpg").exists());
        assert!(!show.join("tvshow.nfo").exists());
        assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
        assert!(!has_any_surviving_main_strm(&show));
    }

    #[tokio::test]
    async fn test_metadata_async_wrappers_match_sync_behavior() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // 1. compute_file_md5_async
        let sample = root.join("sample.nfo");
        std::fs::write(&sample, b"<movie><title>Async</title></movie>").unwrap();
        let sync_md5 = compute_file_md5(&sample).unwrap();
        let async_md5 = compute_file_md5_async(sample.clone()).await.unwrap();
        assert_eq!(async_md5, sync_md5);

        // 2. smart_delete_local_folder_subtree_async
        let show = root.join("ShowAsync");
        std::fs::create_dir_all(show.join("Season 1")).unwrap();
        std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
        std::fs::write(show.join("Season 1/E01.strm"), b"http://example.com/1").unwrap();
        std::fs::write(show.join("Season 1/E01.nfo"), b"<ep/>").unwrap();
        let exts: HashSet<String> = [".nfo".into(), ".jpg".into()].into_iter().collect();
        let del_res = smart_delete_local_folder_subtree_async(
            root.to_path_buf(),
            show.clone(),
            exts,
            false,
            true,
            false,
        )
        .await
        .unwrap();
        assert!(del_res.used_direct_fastpath);
        assert_eq!(del_res.deleted_strm_count, 1);
        assert!(!show.exists());

        // 3. gc_after_strms_deleted_batch_async
        let show2 = root.join("ShowGc");
        let s1 = show2.join("Season 1");
        std::fs::create_dir_all(&s1).unwrap();
        let ep = s1.join("ShowGc - S01E01.strm");
        let nfo = s1.join("ShowGc - S01E01.nfo");
        std::fs::write(&ep, b"http://example.com/2").unwrap();
        std::fs::write(&nfo, b"<ep/>").unwrap();
        std::fs::remove_file(&ep).unwrap();

        let removed =
            gc_after_strms_deleted_batch_async(root.to_path_buf(), vec![ep], false, true, false)
                .await
                .unwrap();
        assert!(removed.iter().any(|p| p == &nfo));
        assert!(!nfo.exists());
    }
}
