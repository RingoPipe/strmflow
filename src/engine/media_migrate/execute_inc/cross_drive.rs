use super::super::execute_fm::{
    push_dual_emby_events, regenerate_folder_strms_sync, regenerate_single_file_strm_sync,
};
use super::super::fs_move::reclaim_stashed_meta_to_target;
use super::super::plan::match_cloud_path_to_task;
use super::super::stash::{
    find_and_claim_matching_stash, record_claimed_move_receipt, ClaimedMoveReceipt,
};
use super::super::types::{LocalMoveConflictPolicy, MigratedChangeSet, ResolvedTaskBinding};
use super::local_apply::apply_direct_binding_move;
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{CloudNode, DownstreamChangeEvent, DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) struct CrossDriveReconcileCtx<'a> {
    pub coord: &'a SyncCoordinator,
    pub drive: &'a DriveRecord,
    pub all_tasks: &'a [SyncTask],
    pub all_drives: &'a HashMap<String, DriveRecord>,
    pub apply_snapshot: &'a IncrementalApplySnapshot,
    pub policy: LocalMoveConflictPolicy,
    pub ctrl: Option<&'a JobControl>,
}

struct IncomingCrossDriveItem<'a> {
    dst_b: &'a ResolvedTaskBinding,
    ch: &'a ResolvedCloudChange,
    new_p: &'a str,
    item_name: &'a str,
    item_size: i64,
}

async fn reclaim_matching_stash(
    ctx: &CrossDriveReconcileCtx<'_>,
    incoming: &IncomingCrossDriveItem<'_>,
    incoming_files: &[(CloudNode, String)],
    out: &mut MigratedChangeSet,
) -> Result<bool> {
    let Some(stash_rec) = find_and_claim_matching_stash(
        ctx.coord,
        &ctx.drive.drive_id,
        &incoming.ch.file_id,
        incoming.item_name,
        incoming.ch.is_dir,
        incoming_files,
    )
    .await?
    else {
        return Ok(false);
    };

    let lock_roots = vec![incoming.dst_b.mapping_strm_root.clone()];
    let _guard = ctx
        .coord
        .lock_for_strm_dirs_cancellable(&lock_roots, ctx.ctrl)
        .await?;
    let stash_path = PathBuf::from(&stash_rec.stash_dir_path);
    let dst_target_dir = if incoming.ch.is_dir {
        incoming.dst_b.local_path.clone()
    } else {
        incoming
            .dst_b
            .local_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| incoming.dst_b.mapping_strm_root.clone())
    };
    let dst_b_clone = incoming.dst_b.clone();
    let is_dir = incoming.ch.is_dir;
    let item_name_clone = incoming.item_name.to_string();
    let new_p_owned = incoming.new_p.to_string();
    let item_size = incoming.item_size;
    let policy = ctx.policy;
    let incoming_clone = incoming_files.to_vec();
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
    out.protected_roots.push(norm_slash_path(
        &incoming.dst_b.mapping_strm_root.to_string_lossy(),
    ));
    out.emby_events.push(DownstreamChangeEvent {
        action: "create".to_string(),
        media_kind: "strm".to_string(),
        is_dir: incoming.ch.is_dir,
        cloud_rel_path: incoming.new_p.to_string(),
        local_path: norm_slash_path(&incoming.dst_b.local_path.to_string_lossy()),
        file_size: 0,
    });
    ctx.coord.emit_log(
        "INFO",
        "MediaMigrate",
        format!(
            "增量同步跨盘认领暂存元数据 '{}'，恢复 {} 个元数据并重建 {} 个 STRM",
            incoming.new_p, moved_meta, regen
        ),
    );
    Ok(true)
}

async fn match_cross_drive_direct_move(
    ctx: &CrossDriveReconcileCtx<'_>,
    incoming: &IncomingCrossDriveItem<'_>,
    incoming_files: Vec<(CloudNode, String)>,
    out: &mut MigratedChangeSet,
) -> Result<()> {
    let fid = incoming.ch.file_id.clone();
    let other_opt = ctx
        .coord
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
    if other_node.trashed || other_node.drive_id == ctx.drive.drive_id {
        return Ok(());
    }
    let Some(other_drive) = ctx.all_drives.get(&other_node.drive_id) else {
        return Ok(());
    };
    let Some(src_b) = match_cloud_path_to_task(other_drive, ctx.all_tasks, &other_path, true)
    else {
        return Ok(());
    };
    if let Ok((moved_meta, regen)) = apply_direct_binding_move(
        ctx.coord,
        &src_b,
        incoming.dst_b,
        incoming.ch,
        ctx.policy,
        incoming_files,
        ctx.ctrl,
    )
    .await
    {
        record_claimed_move_receipt(
            ctx.coord,
            ClaimedMoveReceipt {
                src_drive_id: &other_drive.drive_id,
                src_task_id: &src_b.task.id,
                file_id: &incoming.ch.file_id,
                is_dir: incoming.ch.is_dir,
                item_name: incoming.item_name,
                src_rel_path: &src_b.rel_path,
                dst_drive_id: &ctx.drive.drive_id,
            },
        )
        .await;
        out.migrated_count += 1;
        out.protected_roots
            .push(norm_slash_path(&src_b.mapping_strm_root.to_string_lossy()));
        out.protected_roots.push(norm_slash_path(
            &incoming.dst_b.mapping_strm_root.to_string_lossy(),
        ));
        push_dual_emby_events(
            &mut out.emby_events,
            &src_b.local_path,
            &incoming.dst_b.local_path,
            &other_path,
            incoming.new_p,
            incoming.ch.is_dir,
        );
        ctx.coord.emit_log(
            "INFO",
            "MediaMigrate",
            format!(
                "增量同步检测到跨盘直连移动 '{}' -> '{}'，无损搬移 {} 个元数据并重建 {} 个 STRM",
                other_path, incoming.new_p, moved_meta, regen
            ),
        );
    }
    Ok(())
}

pub(super) async fn try_reclaim_or_match_cross_drive_add(
    ctx: &CrossDriveReconcileCtx<'_>,
    ch: &ResolvedCloudChange,
    new_p: &str,
    out: &mut MigratedChangeSet,
) -> Result<()> {
    let Some(dst_b) = match_cloud_path_to_task(ctx.drive, ctx.all_tasks, new_p, true) else {
        return Ok(());
    };
    let item_name = ch
        .new_node
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_else(|| ch.old_name.clone());
    let item_size = ch.new_node.as_ref().map(|n| n.size).unwrap_or(0);
    let incoming_files = if ch.is_dir {
        ctx.apply_snapshot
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
    let incoming = IncomingCrossDriveItem {
        dst_b: &dst_b,
        ch,
        new_p,
        item_name: &item_name,
        item_size,
    };

    if reclaim_matching_stash(ctx, &incoming, &incoming_files, out).await? {
        return Ok(());
    }

    match_cross_drive_direct_move(ctx, &incoming, incoming_files, out).await
}
