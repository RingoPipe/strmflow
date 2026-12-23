use super::super::types::{CloudMetaPlan, EmbyForceRefreshInspectResp, MatchedTaskSummary};
use super::classify::{classify_candidates_blocking, LocalClassifyInput};
use super::scope::resolve_cloud_folder_scope;
use crate::api::integrations::emby_path::ResolvedManualEmbyPath;
use crate::engine::SyncCoordinator;
use crate::filemanager::{
    collect_allowed_local_roots, path_to_display_slash, run_blocking_fs, BlockingFsTier,
};
use crate::models::{DriveRecord, SyncTask};
use crate::path_confinement::join_rel_path;
use anyhow::Result;

fn empty_plan(
    resolved: &ResolvedManualEmbyPath,
    matched_task: Option<MatchedTaskSummary>,
    reason: Option<String>,
) -> CloudMetaPlan {
    CloudMetaPlan {
        inspect: EmbyForceRefreshInspectResp {
            resolved_path: resolved.effective_path.clone(),
            rewritten_from: resolved.rewritten_from,
            matched_task,
            cloud_meta_count: 0,
            missing_local_count: 0,
            diff_local_count: 0,
            synced_identical_count: 0,
            oversized_count: 0,
            sample_missing_names: Vec::new(),
            sample_diff_names: Vec::new(),
            can_pull_cloud_meta: false,
            reason,
        },
        task: None,
        drive: None,
        local_dir: None,
        mount_root: String::new(),
        allowed_roots: Vec::new(),
        candidates: Vec::new(),
    }
}

fn build_matched_task_summary(
    task: &SyncTask,
    drive: &DriveRecord,
    cloud_dir_path: String,
    local_dir_path: String,
) -> MatchedTaskSummary {
    MatchedTaskSummary {
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        drive_id: drive.drive_id.clone(),
        drive_name: drive.drive_name.clone(),
        cloud_dir_path,
        local_dir_path,
        conflict_policy: format!("{:?}", task.conflict_policy),
        download_missing_meta: task.download_missing_meta,
    }
}

fn build_inspect_reason(
    cloud_meta_count: usize,
    can_pull_cloud_meta: bool,
    oversized_count: usize,
) -> Option<String> {
    if cloud_meta_count == 0 {
        Some("网盘当前目录未检测到匹配的元数据或图片文件".into())
    } else if !can_pull_cloud_meta && oversized_count > 0 {
        Some(format!(
            "网盘元数据均超出体积上限（{} 个超限已跳过）",
            oversized_count
        ))
    } else if !can_pull_cloud_meta {
        Some("本地元数据已与网盘完全一致，无需重复拉取".into())
    } else {
        None
    }
}

pub(in crate::api::integrations::emby_meta) async fn inspect_manual_emby_metadata_plan(
    coord: &SyncCoordinator,
    resolved: &ResolvedManualEmbyPath,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> Result<CloudMetaPlan> {
    let Some(binding) = resolved.binding.as_ref() else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）".into()),
        ));
    };
    let Some(task) = tasks.iter().find(|t| t.id == binding.task_id).cloned() else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("关联的同步任务不存在或已删除".into()),
        ));
    };
    let Some(drive) = drives
        .iter()
        .find(|d| d.drive_id == binding.drive_id)
        .cloned()
    else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("关联的网盘记录不存在".into()),
        ));
    };

    let Some((folder_id, scope_rel, cloud_dir_path)) =
        resolve_cloud_folder_scope(coord, binding).await?
    else {
        let fallback_local = if binding.rel_path.is_empty() {
            binding.strm_root.clone()
        } else {
            join_rel_path(&binding.strm_root, &binding.rel_path)
                .unwrap_or_else(|_| binding.strm_root.clone())
        };
        let summary = build_matched_task_summary(
            &task,
            &drive,
            binding.cloud_path_for_rel(&binding.rel_path),
            path_to_display_slash(&fallback_local),
        );
        return Ok(empty_plan(
            resolved,
            Some(summary),
            Some("网盘索引中未找到对应目录（请先执行该网盘目录同步）".into()),
        ));
    };

    let local_dir_raw = if scope_rel.is_empty() {
        binding.strm_root.clone()
    } else {
        join_rel_path(&binding.strm_root, &scope_rel)?
    };
    let subtree_files = coord
        .db
        .list_subtree_files_with_rel_path(&drive.drive_id, &folder_id)
        .await?;
    let allowed_roots = collect_allowed_local_roots(coord).await?;

    let classify_in = LocalClassifyInput {
        coord: coord.clone(),
        allowed_roots: allowed_roots.clone(),
        local_dir_raw,
        cloud_dir_path: cloud_dir_path.clone(),
        scope_rel,
        task: task.clone(),
        subtree_files,
    };
    let classified = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "Emby 刷新元数据探测",
        move || classify_candidates_blocking(classify_in),
    )
    .await?;

    let cloud_meta_count = classified.candidates.len() + classified.oversized_count;
    let can_pull_cloud_meta = classified.missing_local_count > 0 || classified.diff_local_count > 0;
    let reason = build_inspect_reason(
        cloud_meta_count,
        can_pull_cloud_meta,
        classified.oversized_count,
    );
    let matched_task = build_matched_task_summary(
        &task,
        &drive,
        cloud_dir_path,
        path_to_display_slash(&classified.local_dir),
    );

    Ok(CloudMetaPlan {
        inspect: EmbyForceRefreshInspectResp {
            resolved_path: resolved.effective_path.clone(),
            rewritten_from: resolved.rewritten_from,
            matched_task: Some(matched_task),
            cloud_meta_count,
            missing_local_count: classified.missing_local_count,
            diff_local_count: classified.diff_local_count,
            synced_identical_count: classified.synced_identical_count,
            oversized_count: classified.oversized_count,
            sample_missing_names: classified.sample_missing_names,
            sample_diff_names: classified.sample_diff_names,
            can_pull_cloud_meta,
            reason,
        },
        task: Some(task),
        drive: Some(drive),
        local_dir: Some(classified.local_dir),
        mount_root: binding.mount_root.clone(),
        allowed_roots,
        candidates: classified.candidates,
    })
}

pub(in crate::api::integrations) async fn inspect_manual_emby_metadata(
    coord: &SyncCoordinator,
    resolved: &ResolvedManualEmbyPath,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> Result<EmbyForceRefreshInspectResp> {
    let plan = inspect_manual_emby_metadata_plan(coord, resolved, tasks, drives).await?;
    Ok(plan.inspect)
}
