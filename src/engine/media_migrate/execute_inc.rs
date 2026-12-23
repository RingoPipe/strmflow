use super::execute_fm::{
    load_move_context, push_dual_emby_events, regenerate_folder_strms_sync,
    regenerate_single_file_strm_sync,
};
use super::fs_move::{
    move_local_folder_tree, move_single_video_paired_local_files, reclaim_stashed_meta_to_target,
};
use super::plan::match_cloud_path_to_task;
use super::stash::{
    create_pending_cross_drive_stash, find_and_claim_matching_stash, now_epoch_secs,
    record_claimed_move_receipt,
};
use super::strm_rewrite::{is_video_file_for_task, task_video_ext_set};
use super::types::{
    LocalMoveConflictPolicy, MigratedChangeSet, NonTaskStrmMode, ResolvedTaskBinding,
};
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{AppConfig, CloudNode, DownstreamChangeEvent, DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn has_surviving_sibling(
    ch: &ResolvedCloudChange,
    apply_snapshot: &IncrementalApplySnapshot,
) -> bool {
    !ch.old_parent_id.is_empty()
        && !ch.old_name.is_empty()
        && apply_snapshot
            .surviving_siblings
            .get(&(
                ch.old_parent_id.clone(),
                ch.old_name.clone(),
                ch.file_id.clone(),
            ))
            .copied()
            .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
async fn apply_direct_binding_move(
    coord: &SyncCoordinator,
    src_b: &ResolvedTaskBinding,
    dst_b: &ResolvedTaskBinding,
    ch: &ResolvedCloudChange,
    policy: LocalMoveConflictPolicy,
    subtree_files: Vec<(CloudNode, String)>,
    ctrl: Option<&JobControl>,
) -> Result<(usize, usize)> {
    let lock_roots = vec![
        src_b.mapping_strm_root.clone(),
        dst_b.mapping_strm_root.clone(),
    ];
    let _guard = coord
        .lock_for_strm_dirs_cancellable(&lock_roots, ctrl)
        .await?;
    let src_l = src_b.local_path.clone();
    let dst_l = dst_b.local_path.clone();
    let src_root = src_b.mapping_strm_root.clone();
    let old_name = if !ch.old_name.is_empty() {
        ch.old_name.clone()
    } else {
        ch.new_node
            .as_ref()
            .map(|n| n.name.clone())
            .unwrap_or_default()
    };
    let new_name = ch
        .new_node
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_else(|| old_name.clone());
    let new_size = ch.new_node.as_ref().map(|n| n.size).unwrap_or(ch.old_size);
    let is_dir = ch.is_dir;
    let dst_b_clone = dst_b.clone();
    let dst_cloud = ch.new_path.clone().unwrap_or_default();

    tokio::task::spawn_blocking(move || -> Result<(usize, usize)> {
        let counts = if is_dir {
            move_local_folder_tree(
                &src_l,
                &dst_l,
                &src_root,
                policy,
                NonTaskStrmMode::RegenerateByTask,
                "",
                "",
            )?
        } else {
            let sp = src_l.parent().unwrap_or(&src_root);
            let dp = dst_l.parent().unwrap_or(&dst_l);
            move_single_video_paired_local_files(
                sp,
                dp,
                &old_name,
                &src_root,
                policy,
                NonTaskStrmMode::RegenerateByTask,
                "",
                "",
            )?
        };
        let regen = if is_dir {
            regenerate_folder_strms_sync(&dst_b_clone, &subtree_files)
        } else {
            regenerate_single_file_strm_sync(&dst_b_clone, &new_name, &dst_cloud, new_size)
        };
        Ok((counts.moved_meta_files, regen))
    })
    .await?
}

async fn apply_intra_task_meta_only_move(
    coord: &SyncCoordinator,
    src_b: &ResolvedTaskBinding,
    dst_b: &ResolvedTaskBinding,
    ch: &ResolvedCloudChange,
    policy: LocalMoveConflictPolicy,
    ctrl: Option<&JobControl>,
) -> Result<usize> {
    let old_name = if !ch.old_name.is_empty() {
        ch.old_name.clone()
    } else {
        ch.new_node
            .as_ref()
            .map(|n| n.name.clone())
            .unwrap_or_default()
    };
    let new_name = ch
        .new_node
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_else(|| old_name.clone());
    if !ch.is_dir && old_name != new_name {
        return Ok(0);
    }
    let lock_roots = vec![src_b.mapping_strm_root.clone()];
    let _guard = coord
        .lock_for_strm_dirs_cancellable(&lock_roots, ctrl)
        .await?;
    let src_l = src_b.local_path.clone();
    let dst_l = dst_b.local_path.clone();
    let src_root = src_b.mapping_strm_root.clone();
    let is_dir = ch.is_dir;

    tokio::task::spawn_blocking(move || -> Result<usize> {
        let counts = if is_dir {
            move_local_folder_tree(
                &src_l,
                &dst_l,
                &src_root,
                policy,
                NonTaskStrmMode::MetaOnly,
                "",
                "",
            )?
        } else {
            let sp = src_l.parent().unwrap_or(&src_root);
            let dp = dst_l.parent().unwrap_or(&dst_l);
            move_single_video_paired_local_files(
                sp,
                dp,
                &old_name,
                &src_root,
                policy,
                NonTaskStrmMode::MetaOnly,
                "",
                "",
            )?
        };
        Ok(counts.moved_meta_files)
    })
    .await?
}

#[allow(clippy::too_many_arguments)]
async fn try_reclaim_or_match_cross_drive_add(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    all_tasks: &[SyncTask],
    all_drives: &HashMap<String, DriveRecord>,
    ch: &ResolvedCloudChange,
    new_p: &str,
    apply_snapshot: &IncrementalApplySnapshot,
    policy: LocalMoveConflictPolicy,
    ctrl: Option<&JobControl>,
    out: &mut MigratedChangeSet,
) -> Result<()> {
    let Some(dst_b) = match_cloud_path_to_task(drive, all_tasks, new_p, true) else {
        return Ok(());
    };
    let item_name = ch
        .new_node
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_else(|| ch.old_name.clone());
    let item_size = ch.new_node.as_ref().map(|n| n.size).unwrap_or(0);
    let incoming_files = if ch.is_dir {
        apply_snapshot
            .dir_subtrees
            .get(&ch.file_id)
            .cloned()
            .unwrap_or_default()
    } else {
        ch.new_node
            .clone()
            .map(|n| vec![(n, item_name.clone())])
            .unwrap_or_default()
    };

    if let Some(stash_rec) = find_and_claim_matching_stash(
        coord,
        &drive.drive_id,
        &ch.file_id,
        &item_name,
        ch.is_dir,
        &incoming_files,
    )
    .await?
    {
        let lock_roots = vec![dst_b.mapping_strm_root.clone()];
        let _guard = coord
            .lock_for_strm_dirs_cancellable(&lock_roots, ctrl)
            .await?;
        let stash_path = PathBuf::from(&stash_rec.stash_dir_path);
        let dst_target_dir = if ch.is_dir {
            dst_b.local_path.clone()
        } else {
            dst_b
                .local_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| dst_b.mapping_strm_root.clone())
        };
        let dst_b_clone = dst_b.clone();
        let is_dir = ch.is_dir;
        let item_name_clone = item_name.clone();
        let new_p_owned = new_p.to_string();
        let incoming_clone = incoming_files.clone();
        let (moved_meta, regen) = tokio::task::spawn_blocking(move || -> Result<_> {
            let counts = reclaim_stashed_meta_to_target(&stash_path, &dst_target_dir, policy)?;
            let regen = if is_dir {
                regenerate_folder_strms_sync(&dst_b_clone, &incoming_clone)
            } else {
                regenerate_single_file_strm_sync(
                    &dst_b_clone,
                    &item_name_clone,
                    &new_p_owned,
                    item_size,
                )
            };
            Ok((counts.moved_meta_files, regen))
        })
        .await??;
        out.migrated_count += 1;
        out.protected_roots
            .push(norm_slash_path(&dst_b.mapping_strm_root.to_string_lossy()));
        out.emby_events.push(DownstreamChangeEvent {
            action: "create".to_string(),
            media_kind: "strm".to_string(),
            is_dir: ch.is_dir,
            cloud_rel_path: new_p.to_string(),
            local_path: norm_slash_path(&dst_b.local_path.to_string_lossy()),
            file_size: 0,
        });
        coord.emit_log(
            "INFO",
            "MediaMigrate",
            format!(
                "增量同步跨盘认领暂存元数据 '{}'，恢复 {} 个元数据并重建 {} 个 STRM",
                new_p, moved_meta, regen
            ),
        );
        return Ok(());
    }

    let fid = ch.file_id.clone();
    let other_opt = coord
        .db
        .run_blocking(move |db| {
            let node = db.get_node(&fid)?;
            let path = if node.is_some() {
                db.resolve_node_path(&fid)?
            } else {
                None
            };
            Ok((node, path))
        })
        .await?;
    let (Some(other_node), Some(other_path)) = other_opt else {
        return Ok(());
    };
    if other_node.trashed || other_node.drive_id == drive.drive_id {
        return Ok(());
    }
    let Some(other_drive) = all_drives.get(&other_node.drive_id) else {
        return Ok(());
    };
    let Some(src_b) = match_cloud_path_to_task(other_drive, all_tasks, &other_path, true) else {
        return Ok(());
    };
    if let Ok((moved_meta, regen)) =
        apply_direct_binding_move(coord, &src_b, &dst_b, ch, policy, incoming_files, ctrl).await
    {
        record_claimed_move_receipt(
            coord,
            &other_drive.drive_id,
            &src_b.task.id,
            &ch.file_id,
            ch.is_dir,
            &item_name,
            &src_b.rel_path,
            &drive.drive_id,
        )
        .await;
        out.migrated_count += 1;
        out.protected_roots
            .push(norm_slash_path(&src_b.mapping_strm_root.to_string_lossy()));
        out.protected_roots
            .push(norm_slash_path(&dst_b.mapping_strm_root.to_string_lossy()));
        push_dual_emby_events(
            &mut out.emby_events,
            &src_b.local_path,
            &dst_b.local_path,
            &other_path,
            new_p,
            ch.is_dir,
        );
        coord.emit_log(
            "INFO",
            "MediaMigrate",
            format!(
                "增量同步检测到跨盘直连移动 '{}' -> '{}'，无损搬移 {} 个元数据并重建 {} 个 STRM",
                other_path, new_p, moved_meta, regen
            ),
        );
    }
    Ok(())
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
                if has_surviving_sibling(ch, apply_snapshot) {
                    continue;
                }
                let src_b = match_cloud_path_to_task(drive, &all_tasks, old_p, true);
                let dst_b = match_cloud_path_to_task(drive, &all_tasks, new_p, true);
                let (Some(sb), Some(db)) = (src_b, dst_b) else {
                    continue;
                };
                if coord
                    .db
                    .has_claimed_move_receipt(
                        &drive.drive_id,
                        &sb.task.id,
                        &ch.file_id,
                        receipt_min_ts,
                    )
                    .await
                    .unwrap_or(false)
                {
                    out.skip_delete_file_ids.insert(ch.file_id.clone());
                    out.skip_delete_rel_paths.insert(old_p.to_string());
                    continue;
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
                    continue;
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
        let subtree = if ch.is_dir {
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
        };
        if let Some(rec) = create_pending_cross_drive_stash(
            coord,
            cfg,
            &src_b,
            &ch.file_id,
            ch.is_dir,
            &ch.old_name,
            &subtree,
            src_b.task.protect_subtitles_on_delete,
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
