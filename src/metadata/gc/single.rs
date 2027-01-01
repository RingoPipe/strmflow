use super::super::matcher::{
    extract_shared_episode_or_base_prefix, has_surviving_main_strm_excluding, is_paired_to_stem,
    is_subtitle_file, tracked_read_dir,
};
use super::cleanup::{
    clean_folder_public_assets_dedup, clean_folder_public_assets_from_entries,
    is_safely_within_root, parse_season_number, remove_path,
};
use super::scan::scan_parent_dir_for_single_gc;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
    let scan = scan_parent_dir_for_single_gc(parent_dir, deleted_strm_path)?;

    // If an identical-stem `.strm` somehow still exists, stop immediately
    if scan.surviving_strms_in_dir.iter().any(|s| s == stem) {
        return Ok(removed);
    }

    // Tier 1: version-specific stem paired metadata
    for (p, fname, _) in &scan.entries {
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
        let any_sibling_version_alive = scan.surviving_strms_in_dir.iter().any(|other_stem| {
            other_stem == &shared_prefix
                || extract_shared_episode_or_base_prefix(other_stem).as_deref()
                    == Some(shared_prefix.as_str())
        });
        if !any_sibling_version_alive {
            for (p, fname, _) in &scan.entries {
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
    let has_surviving_in_parent = !scan.surviving_strms_in_dir.is_empty()
        || scan
            .non_ignored_subdirs
            .iter()
            .any(|sd| has_surviving_main_strm_excluding(sd, dry_run_excluded));

    if !has_surviving_in_parent && is_safely_within_root(parent_dir, strm_root) {
        clean_folder_public_assets_from_entries(
            parent_dir,
            &scan.entries,
            protect_subtitles,
            clean_empty_folders,
            dry_run,
            &mut removed,
            &mut removed_set,
        )?;

        // Check Tier 5 show root (grandparent directory, e.g. `/Media/Anime/凡人修仙传` when `Season 1` emptied).
        if let Some(show_root) = parent_dir.parent() {
            if is_safely_within_root(show_root, strm_root) && show_root.exists() {
                // Clean `seasonXX-*` artwork in show_root if `Season X` emptied
                if let Some(season_num) = parse_season_number(parent_dir) {
                    let s_prefix_a = format!("season{season_num:02}-");
                    let s_prefix_b = format!("season{season_num}-");
                    if let Ok(rd) = tracked_read_dir(show_root) {
                        for e in rd.flatten() {
                            if e.file_type().is_ok_and(|ft| ft.is_dir()) {
                                continue;
                            }
                            let sp = e.path();
                            let sn = e.file_name().to_string_lossy().to_lowercase();
                            if protect_subtitles && is_subtitle_file(&sn) {
                                continue;
                            }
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
