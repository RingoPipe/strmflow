use super::super::execute_fm::{load_move_context, push_dual_emby_events};
use super::super::plan::match_cloud_path_to_task;
use super::super::stash::now_epoch_secs;
use super::super::types::{LocalMoveConflictPolicy, MigratedChangeSet};
use super::cross_drive::try_reclaim_or_match_cross_drive_add;
use super::has_surviving_sibling;
use super::local_apply::{apply_direct_binding_move, apply_intra_task_meta_only_move};
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{AppConfig, DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::Result;

#[allow(clippy::too_many_arguments)]
async fn reconcile_same_drive_move(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    all_tasks: &[SyncTask],
    ch: &ResolvedCloudChange,
    old_p: &str,
    new_p: &str,
    apply_snapshot: &IncrementalApplySnapshot,
    policy: LocalMoveConflictPolicy,
    receipt_min_ts: i64,
    ctrl: Option<&JobControl>,
    out: &mut MigratedChangeSet,
) {
    if has_surviving_sibling(ch, apply_snapshot) {
        return;
    }
    let src_b = match_cloud_path_to_task(drive, all_tasks, old_p, true);
    let dst_b = match_cloud_path_to_task(drive, all_tasks, new_p, true);
    let (Some(sb), Some(db)) = (src_b, dst_b) else {
        return;
    };
    if coord
        .db
        .has_claimed_move_receipt(&drive.drive_id, &sb.task.id, &ch.file_id, receipt_min_ts)
        .await
        .unwrap_or(false)
    {
        out.skip_delete_file_ids.insert(ch.file_id.clone());
        out.skip_delete_rel_paths.insert(old_p.to_string());
        return;
    }
    let crosses_task_or_mapping =
        sb.task.id != db.task.id || sb.mapping_strm_root != db.mapping_strm_root;
    if !crosses_task_or_mapping {
        if sb.local_path.parent() != db.local_path.parent() {
            if let Ok(moved_meta) =
                apply_intra_task_meta_only_move(coord, &sb, &db, ch, policy, ctrl).await
            {
                if moved_meta > 0 {
                    coord.emit_log(
                        "INFO",
                        "MediaMigrate",
                        format!(
                            "增量同步检测到同任务跨目录移动 '{}' -> '{}'，已无损搬移 {} 个本地元数据",
                            old_p, new_p, moved_meta
                        ),
                    );
                }
            }
        }
        return;
    }
    let subtree = apply_snapshot
        .dir_subtrees
        .get(&ch.file_id)
        .cloned()
        .unwrap_or_default();
    if let Ok((moved_meta, regen)) =
        apply_direct_binding_move(coord, &sb, &db, ch, policy, subtree, ctrl).await
    {
        if moved_meta > 0 || regen > 0 {
            out.skip_delete_file_ids.insert(ch.file_id.clone());
            out.skip_delete_rel_paths.insert(old_p.to_string());
            out.migrated_count += 1;
            out.protected_roots
                .push(norm_slash_path(&sb.mapping_strm_root.to_string_lossy()));
            out.protected_roots
                .push(norm_slash_path(&db.mapping_strm_root.to_string_lossy()));
            push_dual_emby_events(
                &mut out.emby_events,
                &sb.local_path,
                &db.local_path,
                old_p,
                new_p,
                ch.is_dir,
            );
            coord.emit_log(
                "INFO",
                "MediaMigrate",
                format!(
                    "增量同步检测到同盘移动 '{}' -> '{}'，已无损搬移 {} 个元数据并重建 {} 个 STRM",
                    old_p, new_p, moved_meta, regen
                ),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::engine) async fn reconcile_incremental_moves_before_plan(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    drive: &DriveRecord,
    resolved_changes: &[ResolvedCloudChange],
    apply_snapshot: &IncrementalApplySnapshot,
    dry_run: bool,
    ctrl: Option<&JobControl>,
) -> Result<MigratedChangeSet> {
    let mut out = MigratedChangeSet::default();
    if dry_run || !cfg.strm_defaults.auto_migrate_cross_task_moves || resolved_changes.is_empty() {
        return Ok(out);
    }

    let (_, all_tasks, all_drives) = load_move_context(coord).await?;
    let policy =
        LocalMoveConflictPolicy::from_str_lossy(&cfg.strm_defaults.cross_task_move_conflict_policy);
    let receipt_min_ts = now_epoch_secs() - 24 * 3600;

    for ch in resolved_changes {
        match (ch.old_path.as_deref(), ch.new_path.as_deref()) {
            (Some(old_p), None) => {
                if let Some(src_b) = match_cloud_path_to_task(drive, &all_tasks, old_p, true) {
                    if coord
                        .db
                        .has_claimed_move_receipt(
                            &drive.drive_id,
                            &src_b.task.id,
                            &ch.file_id,
                            receipt_min_ts,
                        )
                        .await
                        .unwrap_or(false)
                    {
                        out.skip_delete_file_ids.insert(ch.file_id.clone());
                        out.skip_delete_rel_paths.insert(old_p.to_string());
                    }
                }
            }
            (Some(old_p), Some(new_p)) if old_p != new_p => {
                reconcile_same_drive_move(
                    coord,
                    drive,
                    &all_tasks,
                    ch,
                    old_p,
                    new_p,
                    apply_snapshot,
                    policy,
                    receipt_min_ts,
                    ctrl,
                    &mut out,
                )
                .await;
            }
            (None, Some(new_p)) => {
                try_reclaim_or_match_cross_drive_add(
                    coord,
                    drive,
                    &all_tasks,
                    &all_drives,
                    ch,
                    new_p,
                    apply_snapshot,
                    policy,
                    ctrl,
                    &mut out,
                )
                .await?;
            }
            _ => {}
        }
    }

    Ok(out)
}
