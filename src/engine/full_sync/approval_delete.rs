use super::approval_delete_fs::{
    execute_approval_deletions_blocking, ApprovalDeleteContext, ApprovalDeleteOutcome,
};
use super::approval_snapshot::{
    build_approval_live_snapshot_from_cloud, build_approval_live_snapshot_from_local,
    is_emby_default_root_approval_batch, normalized_strm_root_keys,
    preload_approval_cloud_subtrees, resolve_default_strm_output_roots, ApprovalCloudSubtree,
};
use crate::engine::locks::lock_mutex_owned_cancellable;
use crate::engine::{ActiveJobGuard, SyncCoordinator};
use crate::job_control::JobControl;
use crate::models::{AppConfig, PendingApprovalBatch, SyncExecutionStats, SyncTask};
use crate::strm::parse_ext_set;
use anyhow::{anyhow, bail, Result};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

struct VerifiedDeleteApprovalState {
    batch: PendingApprovalBatch,
    live_task: Option<SyncTask>,
    effective_roots: Vec<PathBuf>,
    live_cfg: AppConfig,
    is_emby_delete_batch: bool,
    preloaded_cloud_subtrees: Option<Vec<ApprovalCloudSubtree>>,
}

pub(super) async fn resolve_delete_approval_target(
    coord: &SyncCoordinator,
    batch: &PendingApprovalBatch,
    cfg: &AppConfig,
) -> Result<(Option<SyncTask>, Vec<PathBuf>)> {
    if is_emby_default_root_approval_batch(batch) {
        let roots = resolve_default_strm_output_roots(cfg)?;
        return Ok((None, roots));
    }
    let task = coord.db.get_task(&batch.task_id).await?.ok_or_else(|| {
        anyhow!(
            "关联同步任务 '{}' 不存在，已拒绝执行挂起删除批次",
            batch.task_id
        )
    })?;
    let effective_roots = SyncCoordinator::collect_task_strm_roots(&task);
    if effective_roots.is_empty() {
        bail!(
            "关联同步任务 '{}' 未配置有效的 STRM 输出目录，已拒绝执行挂起删除批次",
            task.name
        );
    }
    Ok((Some(task), effective_roots))
}

async fn reverify_approval_batch_and_task(
    coord: &SyncCoordinator,
    batch_id: &str,
    locked_root_keys: &BTreeSet<String>,
    expected_drive_id: Option<&str>,
) -> Result<(
    PendingApprovalBatch,
    Option<SyncTask>,
    Vec<PathBuf>,
    AppConfig,
)> {
    let batch = coord
        .db
        .get_pending_approval(batch_id)
        .await?
        .ok_or_else(|| anyhow!("待审批批次 '{batch_id}' 不存在"))?;
    let cfg = coord.db.load_config()?;
    let (live_task, effective_roots) = resolve_delete_approval_target(coord, &batch, &cfg).await?;
    let target_label = live_task
        .as_ref()
        .map_or(batch.task_name.as_str(), |t| t.name.as_str());
    if normalized_strm_root_keys(&effective_roots) != *locked_root_keys {
        bail!(
            "关联同步任务 '{target_label}' 的 STRM 输出目录在等待锁期间发生变更，已拒绝执行挂起删除批次，请重试"
        );
    }
    if let Some(drive_id) = expected_drive_id {
        if live_task.as_ref().map(|t| t.drive_id.as_str()) != Some(drive_id) {
            bail!(
                "关联同步任务 '{target_label}' 的绑定网盘在等待锁期间发生变更，已拒绝执行挂起删除批次，请重试"
            );
        }
    }
    Ok((batch, live_task, effective_roots, cfg))
}

async fn verify_and_preload_delete_approval_state(
    coord: &SyncCoordinator,
    batch_id: &str,
    initial_task: Option<&SyncTask>,
    locked_root_keys: &BTreeSet<String>,
    job_ctrl: &Arc<JobControl>,
) -> Result<VerifiedDeleteApprovalState> {
    // Re-verify batch and task immediately after acquiring `_fs_guard` so edits while
    // waiting on `strm_dir_locks` cannot run against unlocked roots or a stale drive_id.
    let (mut batch, mut live_task, mut effective_roots, mut live_cfg) =
        reverify_approval_batch_and_task(coord, batch_id, locked_root_keys, None).await?;
    if let Some(ref task) = live_task {
        let initial_mount_group = initial_task.map(|t| t.mount_check_group_id.as_str());
        if initial_mount_group != Some(task.mount_check_group_id.as_str()) {
            coord.ensure_task_mount_healthy(task, &live_cfg).await?;
        }
    }
    let mut is_emby_delete_batch = batch
        .reason
        .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX);

    // Briefly acquire `drive_locks` as a write-barrier and snapshot indexed cloud
    // nodes from SQLite without holding `drive_locks` across any disk I/O.
    let locked_drive_id = live_task
        .as_ref()
        .map(|t| t.drive_id.trim().to_string())
        .filter(|d| !d.is_empty());
    let preloaded_cloud_subtrees = if let Some(locked_drive_id) = locked_drive_id {
        let lock = coord.lock_for_drive(&locked_drive_id);
        let _drive_guard = lock_mutex_owned_cancellable(lock, Some(job_ctrl)).await?;
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }
        (batch, live_task, effective_roots, live_cfg) = reverify_approval_batch_and_task(
            coord,
            batch_id,
            locked_root_keys,
            Some(&locked_drive_id),
        )
        .await?;
        is_emby_delete_batch = batch
            .reason
            .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX);
        if is_emby_delete_batch {
            None
        } else if let Some(task_for_db) = live_task.clone() {
            Some(
                coord
                    .db
                    .run_blocking(move |db| preload_approval_cloud_subtrees(&db, &task_for_db))
                    .await?,
            )
        } else {
            None
        }
    } else {
        None
    };

    Ok(VerifiedDeleteApprovalState {
        batch,
        live_task,
        effective_roots,
        live_cfg,
        is_emby_delete_batch,
        preloaded_cloud_subtrees,
    })
}

async fn run_delete_approval_blocking(
    state: VerifiedDeleteApprovalState,
    job_ctrl_bg: Arc<JobControl>,
) -> Result<(PendingApprovalBatch, ApprovalDeleteOutcome)> {
    let VerifiedDeleteApprovalState {
        mut batch,
        live_task,
        effective_roots,
        live_cfg,
        is_emby_delete_batch,
        preloaded_cloud_subtrees,
    } = state;
    let batch_id_owned = batch.id.clone();
    let delete_folder_paths = std::mem::take(&mut batch.delete_folder_paths);
    let delete_strm_paths = std::mem::take(&mut batch.delete_strm_paths);
    let delete_meta_paths = std::mem::take(&mut batch.delete_meta_paths);

    let outcome = tokio::task::spawn_blocking(move || -> Result<ApprovalDeleteOutcome> {
        let live_snapshot = if is_emby_delete_batch {
            None
        } else if let Some(ref task) = live_task {
            match preloaded_cloud_subtrees {
                Some(subtrees) => Some(build_approval_live_snapshot_from_cloud(
                    task,
                    subtrees,
                    &job_ctrl_bg,
                )?),
                None => Some(build_approval_live_snapshot_from_local(task, &job_ctrl_bg)?),
            }
        } else {
            bail!(
                "挂起删除批次 '{}' 缺少关联同步任务，已拒绝执行",
                batch_id_owned
            );
        };
        if job_ctrl_bg.is_cancelled() {
            bail!("任务已取消");
        }
        let (
            meta_exts,
            protect_subs,
            enable_orphan_gc,
            clean_empty_folders,
            direct_folder_delete_fastpath,
        ) = match live_task {
            Some(ref task) => (
                parse_ext_set(&task.meta_exts),
                task.protect_subtitles_on_delete,
                task.enable_paired_orphan_gc,
                task.clean_empty_folders,
                task.direct_folder_delete_fastpath,
            ),
            None => (
                parse_ext_set(&live_cfg.strm_defaults.default_meta_exts),
                true,
                true,
                false,
                false,
            ),
        };
        execute_approval_deletions_blocking(ApprovalDeleteContext {
            batch_id: batch_id_owned,
            effective_roots,
            delete_folder_paths,
            delete_strm_paths,
            delete_meta_paths,
            meta_exts,
            protect_subs,
            enable_orphan_gc,
            clean_empty_folders,
            direct_folder_delete_fastpath,
            live_snapshot,
            job_ctrl: Some(job_ctrl_bg),
        })
    })
    .await
    .map_err(|e| anyhow!("审批删除执行任务异常: {}", e))??;

    Ok((batch, outcome))
}

pub(super) async fn execute_delete_approval_batch_with_job(
    coord: &SyncCoordinator,
    batch: PendingApprovalBatch,
    t0: Instant,
    job_guard: ActiveJobGuard,
) -> Result<SyncExecutionStats> {
    let batch_id = batch.id.as_str();
    let cfg = coord.db.load_config()?;
    let (initial_task, task_strm_roots) =
        resolve_delete_approval_target(coord, &batch, &cfg).await?;
    let locked_root_keys = normalized_strm_root_keys(&task_strm_roots);
    if let Some(ref task) = initial_task {
        coord.ensure_task_mount_healthy(task, &cfg).await?;
    }

    let job_id = job_guard.id().to_string();
    let job_ctrl = job_guard.control();

    // Acquire `strm_dir_locks` for ALL effective task STRM roots FIRST
    // (strict ordering: `strm_dir_locks` -> `drive_locks`) and hold it across
    // live-state verification and local deletions.
    let _fs_guard = coord
        .lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&job_ctrl))
        .await?;
    if job_ctrl.is_cancelled() {
        bail!("任务已取消");
    }

    let verified = verify_and_preload_delete_approval_state(
        coord,
        batch_id,
        initial_task.as_ref(),
        &locked_root_keys,
        &job_ctrl,
    )
    .await?;
    if job_ctrl.is_cancelled() {
        bail!("任务已取消");
    }
    coord.update_job_progress(&job_id, "正在校验最新状态并执行挂起删除...", 0, None);

    let (batch, outcome) = run_delete_approval_blocking(verified, job_ctrl.clone()).await?;
    let mut stats = SyncExecutionStats {
        task_id: batch.task_id.clone(),
        task_name: batch.task_name.clone(),
        mode: "delete_approved".into(),
        strm_deleted: outcome.strm_deleted,
        meta_deleted_or_gc: outcome.meta_deleted_or_gc,
        folders_fast_deleted: outcome.folders_fast_deleted,
        sample_actions: outcome.sample_actions,
        ..Default::default()
    };

    // Only remove the pending approval row once all local deletions succeeded so failed
    // deletes never silently drop the approval batch.
    let _ = coord.db.take_pending_approval(batch_id).await?;
    stats.duration_ms = t0.elapsed().as_millis();
    coord.db.append_history(&stats).await?;
    let outcome_label = if !stats.errors.is_empty() {
        "error"
    } else {
        "success"
    };
    crate::metrics::record_sync_run(
        "approval_execute",
        outcome_label,
        stats.duration_ms as f64 / 1000.0,
    );
    coord.emit_log(
        "SUCCESS",
        "DeleteGuard",
        format!(
            "已放行任务 '{}' 的挂起删除批次（清理 {} 个 STRM）",
            batch.task_name, stats.strm_deleted
        ),
    );
    Ok(stats)
}
