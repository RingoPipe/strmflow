use crate::engine::helpers::should_use_sync_rclone_barrier;
use crate::engine::locks::{lock_mutex_cancellable, sleep_cancellable};
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::{AppConfig, SyncTask};
use anyhow::{bail, Result};
use std::sync::Arc;
use std::time::Duration;

pub(super) async fn dispatch_deferred_tree_rclone_barrier(
    coord: &SyncCoordinator,
    task: &SyncTask,
    sibling_tasks: &[SyncTask],
    cfg: &AppConfig,
    rclone_hints: &[RcloneRefreshHint],
    task_ctrl: &Arc<JobControl>,
) -> Result<()> {
    if rclone_hints.is_empty() {
        return Ok(());
    }
    let mut all_drive_tasks = Vec::with_capacity(sibling_tasks.len() + 1);
    all_drive_tasks.push(task.clone());
    all_drive_tasks.extend(sibling_tasks.iter().cloned());
    let need_sync_rclone = should_use_sync_rclone_barrier(&all_drive_tasks, cfg);
    let notify_fut = coord.dispatcher.notify_rclone(
        &cfg.rclone_shared_mappings,
        &cfg.rclone_targets,
        rclone_hints,
        need_sync_rclone,
    );
    let rc_logs = tokio::select! {
        biased;
        _ = task_ctrl.cancelled() => bail!("任务已取消"),
        logs = notify_fut => logs,
    };
    let did_rclone = !rc_logs.is_empty();
    for msg in rc_logs {
        coord.emit_log("INFO", "Rclone", msg);
    }
    if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
        sleep_cancellable(
            Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
            Some(task_ctrl.as_ref()),
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn validate_sibling_mounts(
    coord: &SyncCoordinator,
    sibling_tasks: Vec<SyncTask>,
    cfg: &AppConfig,
) -> (Vec<SyncTask>, bool) {
    let mut all_siblings_healthy = true;
    let mut healthy_siblings = Vec::with_capacity(sibling_tasks.len());
    for sibling in sibling_tasks {
        if let Err(e) = coord.ensure_task_mount_healthy(&sibling, cfg).await {
            all_siblings_healthy = false;
            coord.emit_log(
                "ERROR",
                "TreeRebuildReconcile",
                format!("同盘任务 '{}' 建树并发对账失败: {}", sibling.name, e),
            );
        } else {
            healthy_siblings.push(sibling);
        }
    }
    (healthy_siblings, all_siblings_healthy)
}

pub(super) async fn stage_trigger_window_overlay(
    coord: &SyncCoordinator,
    drive_id: &str,
    outcome: &TreeRebuildOutcome,
    all_siblings_healthy: bool,
    task_ctrl: &JobControl,
) -> Result<Option<StagedTreeOverlay>> {
    if !all_siblings_healthy || outcome.deferred_window_changes.is_empty() {
        return Ok(None);
    }
    let lock = coord.lock_for_drive(drive_id);
    let _guard = lock_mutex_cancellable(&lock, Some(task_ctrl)).await?;
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != outcome.token_before {
        return Ok(None);
    }
    let preview_input = outcome.deferred_window_changes.clone();
    let (overlay, _, _, _) = coord
        .db
        .run_blocking(move |db| SyncCoordinator::stage_window_changes(&db, preview_input))
        .await?;
    Ok(Some(overlay))
}
