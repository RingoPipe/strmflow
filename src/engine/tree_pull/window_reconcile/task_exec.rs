use super::super::super::helpers::{count_retryable_apply_errors, should_use_sync_rclone_barrier};
use super::super::super::incremental::PendingTaskDownstream;
use super::super::super::locks::sleep_cancellable;
use super::super::super::overlay::StagedTreeOverlay;
use super::super::super::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{bail, Result};
use std::time::Duration;

pub(super) async fn run_rclone_barrier_cancellable(
    coord: &SyncCoordinator,
    tasks: &[SyncTask],
    cfg: &AppConfig,
    rclone_hints: &[RcloneRefreshHint],
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if rclone_hints.is_empty() {
        return Ok(());
    }
    let need_sync_rclone = should_use_sync_rclone_barrier(tasks, cfg);
    let notify_fut = coord.dispatcher.notify_rclone(
        &cfg.rclone_shared_mappings,
        &cfg.rclone_targets,
        rclone_hints,
        need_sync_rclone,
    );
    let rc_logs = if let Some(c) = ctrl {
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            logs = notify_fut => logs,
        }
    } else {
        notify_fut.await
    };
    let did_rclone = !rc_logs.is_empty();
    for msg in rc_logs {
        coord.emit_log("INFO", "Rclone", msg);
    }
    if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
        sleep_cancellable(
            Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
            ctrl,
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn filter_healthy_tasks(
    coord: &SyncCoordinator,
    tasks: Vec<SyncTask>,
    cfg: &AppConfig,
) -> (bool, Vec<SyncTask>) {
    let mut all_mounts_ok = true;
    let mut healthy_tasks = Vec::with_capacity(tasks.len());
    for t in tasks {
        if let Err(e) = coord.ensure_task_mount_healthy(&t, cfg).await {
            all_mounts_ok = false;
            coord.emit_log(
                "ERROR",
                "TreeRebuildReconcile",
                format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
            );
        } else {
            healthy_tasks.push(t);
        }
    }
    (all_mounts_ok, healthy_tasks)
}

pub(super) async fn reconcile_single_window_task(
    coord: &SyncCoordinator,
    t: SyncTask,
    cfg: &AppConfig,
    expected_token_before: &str,
    window_overlay: Option<&StagedTreeOverlay>,
    parent_ctrl: Option<&JobControl>,
) -> Result<(
    bool,
    Option<SyncExecutionStats>,
    Option<PendingTaskDownstream>,
)> {
    if let Some(p) = parent_ctrl {
        if p.is_cancelled() {
            bail!("任务已取消");
        }
    }
    let linked_job = parent_ctrl.map(|p| {
        let g = coord.begin_job(
            "task_sync",
            &t.id,
            &t.name,
            "建树并发对账",
            "正在准备扫描...",
        );
        let jid = g.id().to_string();
        let ctrl = g.control();
        p.link_child(&ctrl);
        (g, jid, ctrl)
    });
    let existing_job_arg = linked_job
        .as_ref()
        .map(|(_, jid, ctrl)| (jid.clone(), ctrl.clone()));
    let task_name = t.name.clone();
    let (ok, rep, pd) = match Box::pin(coord.run_task_full_sync_body_inner(
        t,
        cfg.clone(),
        SyncTriggerMode::FullTree,
        false,
        DuplicateStrmPolicy::Skip,
        Some("TreeRebuildReconcile"),
        true,
        existing_job_arg,
        None,
        false,
        window_overlay.map(|ov| (expected_token_before, ov)),
    ))
    .await
    {
        Ok((rep, pd)) => {
            let retryable_errs = count_retryable_apply_errors(&rep);
            let ok = retryable_errs == 0;
            if !ok {
                coord.emit_log(
                    "WARN",
                    "TreeRebuildReconcile",
                    format!(
                        "任务 '{}' 建树并发对账存在 {} 项可重试错误，将暂缓推进游标",
                        rep.task_name, retryable_errs
                    ),
                );
            } else if rep.strm_created > 0
                || rep.strm_deleted > 0
                || rep.meta_downloaded > 0
                || rep.meta_deleted_or_gc > 0
            {
                coord.emit_log(
                    "SUCCESS",
                    "TreeRebuildReconcile",
                    format!(
                        "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                        rep.task_name,
                        rep.strm_created,
                        rep.strm_deleted,
                        rep.meta_downloaded,
                        rep.meta_deleted_or_gc
                    ),
                );
            }
            (ok, Some(rep), pd)
        }
        Err(e) => {
            if parent_ctrl.is_some_and(|p| p.is_cancelled()) {
                return Err(e);
            }
            coord.emit_log(
                "ERROR",
                "TreeRebuildReconcile",
                format!("任务 '{}' 建树并发对账失败: {}", task_name, e),
            );
            (false, None, None)
        }
    };
    Ok((ok, rep, pd))
}
