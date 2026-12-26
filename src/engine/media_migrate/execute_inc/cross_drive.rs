use super::super::execute_fm::{
    push_dual_emby_events, regenerate_folder_strms_sync, regenerate_single_file_strm_sync,
};
use super::super::fs_move::reclaim_stashed_meta_to_target;
use super::super::plan::match_cloud_path_to_task;
use super::super::stash::{find_and_claim_matching_stash, record_claimed_move_receipt};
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

#[allow(clippy::too_many_arguments)]
async fn reclaim_matching_stash(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    dst_b: &ResolvedTaskBinding,
    ch: &ResolvedCloudChange,
    new_p: &str,
    item_name: &str,
    item_size: i64,
    incoming_files: &[(CloudNode, String)],
    policy: LocalMoveConflictPolicy,
    ctrl: Option<&JobControl>,
    out: &mut MigratedChangeSet,
) -> Result<bool> {
    let Some(stash_rec) = find_and_claim_matching_stash(
        coord,
        &drive.drive_id,
        &ch.file_id,
        item_name,
        ch.is_dir,
        incoming_files,
    )
    .await?
    else {
        return Ok(false);
    };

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
    let item_name_clone = item_name.to_string();
    let new_p_owned = new_p.to_string();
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
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
async fn match_cross_drive_direct_move(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    all_tasks: &[SyncTask],
    all_drives: &HashMap<String, DriveRecord>,
    dst_b: &ResolvedTaskBinding,
    ch: &ResolvedCloudChange,
    new_p: &str,
    item_name: &str,
    incoming_files: Vec<(CloudNode, String)>,
    policy: LocalMoveConflictPolicy,
    ctrl: Option<&JobControl>,
    out: &mut MigratedChangeSet,
) -> Result<()> {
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
        apply_direct_binding_move(coord, &src_b, dst_b, ch, policy, incoming_files, ctrl).await
    {
        record_claimed_move_receipt(
            coord,
            &other_drive.drive_id,
            &src_b.task.id,
            &ch.file_id,
            ch.is_dir,
            item_name,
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
pub(super) async fn try_reclaim_or_match_cross_drive_add(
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

    if reclaim_matching_stash(
        coord,
        drive,
        &dst_b,
        ch,
        new_p,
        &item_name,
        item_size,
        &incoming_files,
        policy,
        ctrl,
        out,
    )
    .await?
    {
        return Ok(());
    }

    match_cross_drive_direct_move(
        coord,
        drive,
        all_tasks,
        all_drives,
        &dst_b,
        ch,
        new_p,
        &item_name,
        incoming_files,
        policy,
        ctrl,
        out,
    )
    .await
}
