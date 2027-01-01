use super::prefix::{has_monitor_prefix_strictly_inside, has_prunable_ancestor_id};
use crate::db::BlockingReadDb;
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use crate::engine::SyncCoordinator;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
pub(in crate::engine::incremental) fn build_incremental_apply_snapshot(
    db: &BlockingReadDb,
    drive_id: &str,
    changes: &[ResolvedCloudChange],
    overlay: &StagedTreeOverlay,
) -> IncrementalApplySnapshot {
    let mut overlay_copy = overlay.clone();
    build_incremental_apply_snapshot_with_prefixes(db, drive_id, changes, &mut overlay_copy, None)
}

#[cfg(test)]
pub(in crate::engine::incremental) fn build_incremental_apply_snapshot_with_prefixes(
    db: &BlockingReadDb,
    drive_id: &str,
    changes: &[ResolvedCloudChange],
    overlay: &mut StagedTreeOverlay,
    monitor_prefixes: Option<&[String]>,
) -> IncrementalApplySnapshot {
    try_build_incremental_apply_snapshot_with_prefixes(
        db,
        drive_id,
        changes,
        overlay,
        monitor_prefixes,
    )
    .unwrap_or_default()
}

pub(in crate::engine::incremental) fn try_build_incremental_apply_snapshot_with_prefixes(
    db: &BlockingReadDb,
    drive_id: &str,
    changes: &[ResolvedCloudChange],
    overlay: &mut StagedTreeOverlay,
    monitor_prefixes: Option<&[String]>,
) -> Result<IncrementalApplySnapshot> {
    let mut snapshot = IncrementalApplySnapshot::default();
    let mut eligible_dirs: Vec<(&str, &str)> = Vec::new();
    let mut sibling_queries: Vec<(String, String, String)> = Vec::new();

    for ch in changes {
        if ch.is_dir && ch.old_path != ch.new_path {
            if let Some(ref np) = ch.new_path {
                eligible_dirs.push((ch.file_id.as_str(), np.as_str()));
            }
        }
        if !ch.old_parent_id.is_empty()
            && !ch.old_name.is_empty()
            && (ch.new_path.is_none() || ch.old_path != ch.new_path)
        {
            sibling_queries.push((
                ch.old_parent_id.clone(),
                ch.old_name.clone(),
                ch.file_id.clone(),
            ));
        }
    }

    if !eligible_dirs.is_empty() {
        let mut dir_root_ids: Vec<String> = Vec::with_capacity(eligible_dirs.len());
        let mut seen_dir_ids: HashSet<&str> = HashSet::with_capacity(eligible_dirs.len());
        if let Some(prefixes) = monitor_prefixes {
            eligible_dirs.sort_by_key(|(_, path)| path.len());
            let mut prunable_ancestor_ids: HashSet<&str> =
                HashSet::with_capacity(eligible_dirs.len());
            let mut parent_cache: HashMap<String, Option<String>> = HashMap::new();
            for (file_id, new_path) in eligible_dirs {
                if has_prunable_ancestor_id(
                    db,
                    drive_id,
                    overlay,
                    file_id,
                    &prunable_ancestor_ids,
                    &mut parent_cache,
                ) {
                    continue;
                }
                if seen_dir_ids.insert(file_id) {
                    dir_root_ids.push(file_id.to_string());
                }
                if !has_monitor_prefix_strictly_inside(new_path, prefixes) {
                    prunable_ancestor_ids.insert(file_id);
                }
            }
        } else {
            for (file_id, _) in eligible_dirs {
                if seen_dir_ids.insert(file_id) {
                    dir_root_ids.push(file_id.to_string());
                }
            }
        }

        // Propagate DB read errors so moved/added directories never silently drop descendants.
        snapshot.dir_subtrees =
            overlay.list_subtrees_files_with_rel_path_batch(db, drive_id, &dir_root_ids)?;
    }

    if !sibling_queries.is_empty() {
        // Fail closed on DB errors so surviving-sibling protection is never silently bypassed.
        snapshot.surviving_siblings =
            overlay.find_surviving_siblings_batch(db, drive_id, &sibling_queries)?;
    }

    Ok(snapshot)
}

pub(in crate::engine::incremental) async fn build_cas_apply_snapshot(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    resolved_changes: &mut Vec<ResolvedCloudChange>,
    overlay: &mut StagedTreeOverlay,
    monitor_prefixes: Vec<String>,
) -> Result<Option<IncrementalApplySnapshot>> {
    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    let changes_moved = std::mem::take(resolved_changes);
    let mut ov_moved = std::mem::take(overlay);
    let (changes_back, ov_back, snapshot_opt) = coord
        .db
        .run_blocking(move |bdb| {
            let cur_token = bdb
                .get_drive(&drive_id_owned)?
                .map_or_default(|d| d.start_page_token);
            if cur_token != base_token_owned {
                return Ok((changes_moved, ov_moved, None));
            }
            let snap = try_build_incremental_apply_snapshot_with_prefixes(
                &bdb,
                &drive_id_owned,
                &changes_moved,
                &mut ov_moved,
                Some(&monitor_prefixes),
            )?;
            Ok((changes_moved, ov_moved, Some(snap)))
        })
        .await?;
    *resolved_changes = changes_back;
    *overlay = ov_back;
    Ok(snapshot_opt)
}
