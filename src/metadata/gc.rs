use super::matcher::{
    extract_shared_episode_or_base_prefix, has_surviving_main_strm_excluding,
    has_surviving_main_strm_excluding_set, is_ignored_aux_dirname, is_paired_to_stem,
    is_subtitle_file, matches_any_paired_stem, tracked_read_dir, FOLDER_PUBLIC_FILES,
    FOLDER_PUBLIC_SUBDIRS,
};
use anyhow::Result;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct BatchDirScan {
    surviving_strms_in_dir: HashSet<String>,
    entries: Vec<(PathBuf, String, bool)>,
    non_ignored_subdirs: Vec<PathBuf>,
}

fn scan_parent_dir_for_batch_gc(
    parent_dir: &Path,
    deleted_paths_in_dir: &HashSet<&Path>,
) -> Result<BatchDirScan> {
    let mut surviving_strms_in_dir: HashSet<String> = HashSet::new();
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    let mut non_ignored_subdirs: Vec<PathBuf> = Vec::new();
    for entry in tracked_read_dir(parent_dir)? {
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
    Ok(BatchDirScan {
        surviving_strms_in_dir,
        entries,
        non_ignored_subdirs,
    })
}

fn gc_batch_tier1_paired_metadata(
    entries: &[(PathBuf, String, bool)],
    active_stems: &HashSet<String>,
    protect_subtitles: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    for (p, fname, _) in entries {
        if matches_any_paired_stem(fname, active_stems) {
            if protect_subtitles && is_subtitle_file(fname) {
                continue;
            }
            remove_path(p, dry_run)?;
            if removed_set.insert(p.clone()) {
                removed.push(p.clone());
            }
        }
    }
    Ok(())
}

fn gc_batch_tier3_shared_prefix_metadata(
    entries: &[(PathBuf, String, bool)],
    active_stems: &HashSet<String>,
    surviving_strms_in_dir: &HashSet<String>,
    protect_subtitles: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    let mut surviving_shared_prefixes: HashSet<String> = HashSet::new();
    for s in surviving_strms_in_dir {
        if let Some(pref) = extract_shared_episode_or_base_prefix(s) {
            surviving_shared_prefixes.insert(pref);
        }
    }
    let mut orphan_shared_prefixes: HashSet<String> = HashSet::new();
    for stem in active_stems {
        if let Some(shared_prefix) = extract_shared_episode_or_base_prefix(stem) {
            let any_sibling_version_alive = surviving_strms_in_dir.contains(&shared_prefix)
                || surviving_shared_prefixes.contains(&shared_prefix);
            if !any_sibling_version_alive {
                orphan_shared_prefixes.insert(shared_prefix);
            }
        }
    }
    if orphan_shared_prefixes.is_empty() {
        return Ok(());
    }
    for (p, fname, _) in entries {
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
    Ok(())
}

struct Tier4GcState<'a> {
    strm_root: &'a Path,
    dry_run_excluded_set: &'a HashSet<&'a Path>,
    protect_subtitles: bool,
    clean_empty_folders: bool,
    dry_run: bool,
    removed: &'a mut Vec<PathBuf>,
    removed_set: &'a mut HashSet<PathBuf>,
    affected_show_roots: &'a mut BTreeMap<PathBuf, BTreeSet<u32>>,
}

fn gc_batch_tier4_folder_public_assets(
    parent_dir: &Path,
    scan: &BatchDirScan,
    state: &mut Tier4GcState<'_>,
) -> Result<()> {
    let has_surviving_in_parent = !scan.surviving_strms_in_dir.is_empty()
        || scan
            .non_ignored_subdirs
            .iter()
            .any(|sd| has_surviving_main_strm_excluding_set(sd, state.dry_run_excluded_set));

    if !has_surviving_in_parent
        && parent_dir != state.strm_root
        && parent_dir.starts_with(state.strm_root)
    {
        clean_folder_public_assets_from_entries(
            parent_dir,
            &scan.entries,
            state.protect_subtitles,
            state.clean_empty_folders,
            state.dry_run,
            state.removed,
            state.removed_set,
        )?;

        if let Some(show_root) = parent_dir.parent() {
            if show_root != state.strm_root
                && show_root.starts_with(state.strm_root)
                && show_root.exists()
            {
                let seasons = state
                    .affected_show_roots
                    .entry(show_root.to_path_buf())
                    .or_default();
                if let Some(season_num) = parse_season_number(parent_dir) {
                    seasons.insert(season_num);
                }
            }
        }
    }
    Ok(())
}

fn gc_batch_tier5_show_roots(
    affected_show_roots: BTreeMap<PathBuf, BTreeSet<u32>>,
    dry_run_excluded_set: &HashSet<&Path>,
    protect_subtitles: bool,
    clean_empty_folders: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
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

        if !has_surviving_main_strm_excluding_set(&show_root, dry_run_excluded_set) {
            clean_folder_public_assets_dedup(
                &show_root,
                protect_subtitles,
                clean_empty_folders,
                dry_run,
                removed,
                removed_set,
            )?;
        }
    }
    Ok(())
}

/// Executes 5-tier paired orphan metadata GC after a `.strm` at `deleted_strm_path` has been removed.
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

    // Tier 1: version-specific stem paired metadata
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

    // Tier 3: multi-version episode/movie shared prefix metadata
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

    // Tier 4 & Tier 5: season / movie / show-root public assets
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

        // Check Tier 5 show root (grandparent directory, e.g. `/Media/Anime/凡人修仙传` when `Season 1` emptied).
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

/// Directory-grouped batch 5-tier paired orphan metadata GC for bulk `.strm` deletions.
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
        let scan = scan_parent_dir_for_batch_gc(&parent_dir, &deleted_paths_in_dir)?;

        // Collect unique stems of deleted `.strm` files whose identical stem is not still alive
        let mut active_stems: HashSet<String> = HashSet::new();
        for p in &deleted_in_dir {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if !scan.surviving_strms_in_dir.contains(stem) {
                    active_stems.insert(stem.to_string());
                }
            }
        }
        if active_stems.is_empty() {
            continue;
        }

        // Tier 1: version-specific stem paired metadata
        gc_batch_tier1_paired_metadata(
            &scan.entries,
            &active_stems,
            protect_subtitles,
            dry_run,
            &mut removed,
            &mut removed_set,
        )?;

        // Tier 3: multi-version episode/movie shared prefix metadata
        gc_batch_tier3_shared_prefix_metadata(
            &scan.entries,
            &active_stems,
            &scan.surviving_strms_in_dir,
            protect_subtitles,
            dry_run,
            &mut removed,
            &mut removed_set,
        )?;

        // Tier 4: season / movie folder public assets
        let mut tier4_state = Tier4GcState {
            strm_root,
            dry_run_excluded_set: &dry_run_excluded_set,
            protect_subtitles,
            clean_empty_folders,
            dry_run,
            removed: &mut removed,
            removed_set: &mut removed_set,
            affected_show_roots: &mut affected_show_roots,
        };
        gc_batch_tier4_folder_public_assets(&parent_dir, &scan, &mut tier4_state)?;
    }

    // Tier 5: show-root public assets (evaluated once per unique show_root)
    gc_batch_tier5_show_roots(
        affected_show_roots,
        &dry_run_excluded_set,
        protect_subtitles,
        clean_empty_folders,
        dry_run,
        &mut removed,
        &mut removed_set,
    )?;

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

pub(super) fn clean_folder_public_assets(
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
