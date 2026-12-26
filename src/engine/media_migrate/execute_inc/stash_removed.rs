use super::super::plan::match_cloud_path_to_task;
use super::super::stash::{create_pending_cross_drive_stash, PendingStashInput};
use super::super::strm_rewrite::{is_video_file_for_task, task_video_ext_set};
use super::super::types::MigratedChangeSet;
use super::has_surviving_sibling;
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{AppConfig, CloudNode, DriveRecord, SyncTask};
use anyhow::Result;
use std::collections::HashSet;

async fn load_removed_subtree(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    ch: &ResolvedCloudChange,
    apply_snapshot: &IncrementalApplySnapshot,
) -> Vec<(CloudNode, String)> {
    if ch.is_dir {
        let cached = apply_snapshot
            .dir_subtrees
            .get(&ch.file_id)
            .cloned()
            .unwrap_or_default();
        if cached.is_empty() {
            let did = drive.drive_id.clone();
            let fid = ch.file_id.clone();
            coord
                .db
                .run_blocking(move |db| db.list_subtree_files_with_rel_path(&did, &fid))
                .await
                .unwrap_or_default()
        } else {
            cached
        }
    } else {
        vec![(
            CloudNode {
                id: ch.file_id.clone(),
                drive_id: drive.drive_id.clone(),
                parent_id: ch.old_parent_id.clone(),
                name: ch.old_name.clone(),
                mime_type: String::new(),
                is_dir: false,
                size: ch.old_size,
                md5_checksum: ch.old_md5.clone(),
                modified_time: 0,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: true,
            },
            ch.old_name.clone(),
        )]
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::engine) async fn stash_incremental_removed_changes(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    drive: &DriveRecord,
    tasks: &[SyncTask],
    blocked_task_ids: &HashSet<String>,
    resolved_changes: &[ResolvedCloudChange],
    apply_snapshot: &IncrementalApplySnapshot,
    skip_set: &MigratedChangeSet,
    ctrl: Option<&JobControl>,
) -> Result<usize> {
    if !cfg.strm_defaults.auto_migrate_cross_task_moves || resolved_changes.is_empty() {
        return Ok(0);
    }
    let has_other_drive_task = coord
        .db
        .list_tasks()
        .await
        .map(|all| {
            all.iter()
                .any(|t| t.enabled && t.drive_id != drive.drive_id)
        })
        .unwrap_or(false);
    if !has_other_drive_task {
        return Ok(0);
    }

    let mut stashed = 0usize;
    for ch in resolved_changes {
        if ctrl.is_some_and(|c| c.is_cancelled()) {
            break;
        }
        let (Some(old_p), None) = (ch.old_path.as_deref(), ch.new_path.as_deref()) else {
            continue;
        };
        if has_surviving_sibling(ch, apply_snapshot)
            || skip_set.skip_delete_file_ids.contains(&ch.file_id)
            || skip_set.skip_delete_rel_paths.contains(old_p)
        {
            continue;
        }
        let Some(src_b) = match_cloud_path_to_task(drive, tasks, old_p, true) else {
            continue;
        };
        if blocked_task_ids.contains(&src_b.task.id) {
            continue;
        }
        if !ch.is_dir {
            let video_exts = task_video_ext_set(&src_b.task);
            if !is_video_file_for_task(&ch.old_name, &video_exts)
                || !src_b.task.enable_paired_orphan_gc
            {
                continue;
            }
        }
        let lock_roots = vec![src_b.mapping_strm_root.clone()];
        let _guard = coord
            .lock_for_strm_dirs_cancellable(&lock_roots, ctrl)
            .await?;
        let subtree = load_removed_subtree(coord, drive, ch, apply_snapshot).await;
        if let Some(rec) = create_pending_cross_drive_stash(
            coord,
            cfg,
            &src_b,
            PendingStashInput {
                file_id: &ch.file_id,
                is_dir: ch.is_dir,
                item_name: &ch.old_name,
                subtree_files: &subtree,
                protect_subtitles: src_b.task.protect_subtitles_on_delete,
            },
        )
        .await?
        {
            stashed += 1;
            coord.emit_log(
                "INFO",
                "MediaMigrate",
                format!(
                    "已暂存 '{}' 的 {} 个本地元数据（TTL {} 分钟），等待跨盘目标任务自动认领",
                    old_p,
                    rec.meta_count,
                    cfg.strm_defaults
                        .cross_drive_stash_ttl_minutes
                        .clamp(1, 120)
                ),
            );
        }
    }
    Ok(stashed)
}
