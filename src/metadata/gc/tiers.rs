use super::super::matcher::{
    extract_shared_episode_or_base_prefix, has_surviving_main_strm_excluding_set, is_subtitle_file,
    matches_any_paired_stem, tracked_read_dir,
};
use super::cleanup::{
    clean_folder_public_assets_dedup, clean_folder_public_assets_from_entries,
    is_safely_within_root, parse_season_number, remove_path,
};
use super::scan::BatchDirScan;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

pub(super) struct Tier4GcState<'a> {
    pub(super) strm_root: &'a Path,
    pub(super) dry_run_excluded_set: &'a HashSet<&'a Path>,
    pub(super) protect_subtitles: bool,
    pub(super) clean_empty_folders: bool,
    pub(super) dry_run: bool,
    pub(super) removed: &'a mut Vec<PathBuf>,
    pub(super) removed_set: &'a mut HashSet<PathBuf>,
    pub(super) affected_show_roots: &'a mut BTreeMap<PathBuf, BTreeSet<u32>>,
}

pub(super) fn gc_batch_tier1_paired_metadata(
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

pub(super) fn gc_batch_tier3_shared_prefix_metadata(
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

pub(super) fn gc_batch_tier4_folder_public_assets(
    parent_dir: &Path,
    scan: &BatchDirScan,
    state: &mut Tier4GcState<'_>,
) -> Result<()> {
    let has_surviving_in_parent = !scan.surviving_strms_in_dir.is_empty()
        || scan
            .non_ignored_subdirs
            .iter()
            .any(|sd| has_surviving_main_strm_excluding_set(sd, state.dry_run_excluded_set));

    if !has_surviving_in_parent && is_safely_within_root(parent_dir, state.strm_root) {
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
            if is_safely_within_root(show_root, state.strm_root) && show_root.exists() {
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

pub(super) fn gc_batch_tier5_show_roots(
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
                .flat_map(|&num| [format!("season{num:02}-"), format!("season{num}-")])
                .collect();
            if let Ok(rd) = tracked_read_dir(&show_root) {
                for e in rd.flatten() {
                    if e.file_type().is_ok_and(|ft| ft.is_dir()) {
                        continue;
                    }
                    let sp = e.path();
                    if removed_set.contains(&sp) {
                        continue;
                    }
                    let sn = e.file_name().to_string_lossy().to_lowercase();
                    if protect_subtitles && is_subtitle_file(&sn) {
                        continue;
                    }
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
