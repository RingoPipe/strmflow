use super::scan::scan_parent_dir_for_batch_gc;
use super::tiers::{
    gc_batch_tier1_paired_metadata, gc_batch_tier3_shared_prefix_metadata,
    gc_batch_tier4_folder_public_assets, gc_batch_tier5_show_roots, Tier4GcState,
};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Directory-grouped batch 5-tier paired orphan metadata GC for bulk `.strm` deletions.
///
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
    .map_err(|e| anyhow::anyhow!("批量孤儿元数据 GC 异步任务异常: {e}"))?
}
