use super::super::execute_fm::{regenerate_folder_strms_sync, regenerate_single_file_strm_sync};
use super::super::fs_move::{move_local_folder_tree, move_single_video_paired_local_files};
use super::super::types::{LocalMoveConflictPolicy, NonTaskStrmMode, ResolvedTaskBinding};
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::CloudNode;
use anyhow::Result;

#[allow(clippy::too_many_arguments)]
pub(super) async fn apply_direct_binding_move(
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

pub(super) async fn apply_intra_task_meta_only_move(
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
