use super::super::helpers::is_pure_attribute_touch;
use super::super::overlay::StagedTreeOverlay;
use super::super::SyncCoordinator;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::models::*;
use anyhow::Result;

/// Read-only staging of window changes against `db` without mutating SQLite.
pub(super) fn stage_window_changes(
    db: &BlockingReadDb,
    coalesced: Vec<DriveChangeEntry>,
) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
    let mut rclone_hints = Vec::new();
    let mut changed_paths = Vec::new();
    let mut has_unresolved_delete = false;
    let mut overlay = StagedTreeOverlay::default();
    let mut alive: Vec<(DriveChangeEntry, Option<String>, bool, String, i64)> = Vec::new();
    let mut deleted: Vec<(DriveChangeEntry, Option<String>, bool)> = Vec::new();

    let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
    let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;

    for ch in coalesced {
        let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
            Some((n, p)) => (Some(n), p),
            None => (None, None),
        };
        let is_dir = ch
            .node
            .as_ref()
            .map(|n| n.is_dir)
            .or_else(|| old_node.as_ref().map(|o| o.is_dir))
            .unwrap_or(false);
        let (old_md5, old_size) = old_node
            .as_ref()
            .map(|o| (o.md5_checksum.clone(), o.size))
            .unwrap_or_default();
        if ch.removed_or_trashed {
            deleted.push((ch, old_path, is_dir));
        } else {
            alive.push((ch, old_path, is_dir, old_md5, old_size));
        }
    }

    for (ch, _, _, _, _) in &alive {
        if let Some(ref node) = ch.node {
            overlay.upsert(node.clone());
        }
    }
    for (ch, old_path, is_dir, old_md5, old_size) in alive {
        let new_path = if let Some(ref node) = ch.node {
            overlay.resolve_node_path_cached(db, &node.id)?
        } else {
            None
        };
        if is_pure_attribute_touch(
            is_dir,
            old_path.as_deref(),
            new_path.as_deref(),
            &old_md5,
            old_size,
            ch.node.as_ref(),
        ) {
            continue;
        }
        if let Some(op) = old_path {
            changed_paths.push(op.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: op,
                is_dir,
                is_deleted: true,
            });
        }
        if let Some(np) = new_path {
            changed_paths.push(np.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: np,
                is_dir,
                is_deleted: false,
            });
        }
    }

    for (ch, old_path, is_dir) in deleted {
        if let Some(op) = old_path {
            changed_paths.push(op.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: op,
                is_dir,
                is_deleted: true,
            });
            if is_dir {
                overlay.mark_deleted_dir(ch.file_id);
            } else {
                overlay.mark_deleted_file(ch.file_id);
            }
        } else {
            has_unresolved_delete = true;
            overlay.mark_deleted_file(ch.file_id);
        }
    }

    Ok((overlay, rclone_hints, changed_paths, has_unresolved_delete))
}

pub(super) fn apply_window_changes_to_db(
    db: &BlockingWriteDb,
    drive_id: &str,
    coalesced: Vec<DriveChangeEntry>,
    token_to_commit: Option<&str>,
) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
    let (overlay, rclone_hints, changed_paths, has_unresolved_delete) =
        stage_window_changes(db, coalesced)?;
    let ordered = overlay.ordered_upserts();
    db.commit_incremental_batch(
        drive_id,
        &ordered,
        &overlay.deleted_dir_ids,
        &overlay.deleted_file_ids,
        token_to_commit,
        &crate::db::IncrementalCommitSideEffects::default(),
    )?;

    Ok((rclone_hints, changed_paths, has_unresolved_delete))
}

/// Caller MUST hold `coord.lock_for_drive(drive_id)`.
pub(super) async fn commit_deferred_window_changes_cas_locked(
    coord: &SyncCoordinator,
    drive_id: &str,
    drive_name: &str,
    expected_token_before: &str,
    deferred_window_changes: Vec<DriveChangeEntry>,
    pending_window_token: Option<&str>,
) -> Result<bool> {
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != expected_token_before {
        coord.emit_log(
            "INFO",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期已有并发增量同步将游标推进至 {}（原基准 {}），跳过重复应用窗口变更与回退游标",
                drive_name, cur_token, expected_token_before
            ),
        );
        return Ok(false);
    }
    if !deferred_window_changes.is_empty() || pending_window_token.is_some() {
        let drive_id_owned = drive_id.to_string();
        let wtok_owned = pending_window_token.map(str::to_string);
        coord
            .db
            .run_blocking_write(move |db| {
                apply_window_changes_to_db(
                    &db,
                    &drive_id_owned,
                    deferred_window_changes,
                    wtok_owned.as_deref(),
                )
            })
            .await?;
    }
    Ok(true)
}

pub(super) fn select_affected_tasks_for_window_changes(
    tasks: &[SyncTask],
    drive_name: &str,
    changed_paths: &[String],
    has_unresolved_delete: bool,
) -> Vec<SyncTask> {
    if has_unresolved_delete {
        return tasks.to_vec();
    }
    tasks
        .iter()
        .filter(|t| {
            let mappings = t.effective_mappings();
            mappings.iter().any(|m| {
                let prefix = SyncCoordinator::normalize_monitor_prefix(drive_name, &m.cloud_path);
                changed_paths
                    .iter()
                    .any(|cp| SyncCoordinator::strip_monitor_scope(cp, &prefix).is_some())
            })
        })
        .cloned()
        .collect()
}
