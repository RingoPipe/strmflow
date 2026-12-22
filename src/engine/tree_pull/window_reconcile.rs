use super::super::helpers::{count_retryable_apply_errors, should_use_sync_rclone_barrier};
use super::super::incremental::PendingTaskDownstream;
use super::super::locks::{lock_mutex_cancellable, sleep_cancellable};
use super::super::overlay::StagedTreeOverlay;
use super::super::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use super::{
    commit_deferred_window_changes_cas_locked, select_affected_tasks_for_window_changes,
    stage_window_changes, TreeRebuildOutcome,
};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{bail, Result};
use std::time::Duration;

pub(in crate::engine) struct TreeWindowReconcileContext<'a> {
    pub(in crate::engine) drive_id: &'a str,
    pub(in crate::engine) drive_name: &'a str,
    pub(in crate::engine) expected_token_before: &'a str,
    pub(in crate::engine) deferred_window_changes: Vec<DriveChangeEntry>,
    pub(in crate::engine) pending_window_token: Option<&'a str>,
    pub(in crate::engine) healthy_tasks: Vec<SyncTask>,
    pub(in crate::engine) cfg: &'a AppConfig,
    pub(in crate::engine) allow_window_commit: bool,
    pub(in crate::engine) parent_ctrl: Option<&'a JobControl>,
}

async fn commit_deferred_window_unlocked(
    coord: &SyncCoordinator,
    drive_id: &str,
    outcome: &TreeRebuildOutcome,
    deferred_window_changes: Vec<DriveChangeEntry>,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if deferred_window_changes.is_empty() && outcome.pending_window_token.is_none() {
        return Ok(());
    }
    let lock = coord.lock_for_drive(drive_id);
    let _guard = lock_mutex_cancellable(&lock, ctrl).await?;
    let _ = commit_deferred_window_changes_cas_locked(
        coord,
        drive_id,
        &outcome.drive.drive_name,
        &outcome.token_before,
        deferred_window_changes,
        outcome.pending_window_token.as_deref(),
    )
    .await?;
    Ok(())
}

async fn run_rclone_barrier_cancellable(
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

async fn filter_healthy_tasks(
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

pub(super) async fn reconcile_post_pull_window(
    coord: &SyncCoordinator,
    drive_id: &str,
    had_prior_token: bool,
    outcome: TreeRebuildOutcome,
    effective_ctrl: Option<&JobControl>,
) -> Result<Vec<PendingTaskDownstream>> {
    if !had_prior_token || (outcome.window_change_count == 0 && !outcome.needs_reconcile) {
        let deferred = outcome.deferred_window_changes.clone();
        commit_deferred_window_unlocked(coord, drive_id, &outcome, deferred, effective_ctrl)
            .await?;
        return Ok(Vec::new());
    }

    let cfg = coord.db.load_config()?;
    let tasks: Vec<SyncTask> = coord
        .db
        .list_tasks()
        .await?
        .into_iter()
        .filter(|t| t.enabled && t.drive_id == drive_id)
        .collect();
    let affected_tasks = select_affected_tasks_for_window_changes(
        &tasks,
        &outcome.drive.drive_name,
        &outcome.changed_paths,
        outcome.has_unresolved_delete,
    );

    if !affected_tasks.is_empty() {
        coord.emit_log(
            "INFO",
            "TreeSync",
            format!(
                "网盘 '{}' 建树窗口期捕获 {} 条并发变更，正在对 {} 个受影响任务执行本地差量对账...",
                outcome.drive.drive_name,
                outcome.window_change_count,
                affected_tasks.len()
            ),
        );
    }

    let (_, _, pending_downstream) = reconcile_tasks_after_tree_rebuild(
        coord,
        drive_id,
        outcome,
        affected_tasks,
        &cfg,
        effective_ctrl,
    )
    .await?;
    Ok(pending_downstream)
}

async fn build_window_overlay_if_matching(
    coord: &SyncCoordinator,
    lock: &tokio::sync::Mutex<()>,
    ctx: &TreeWindowReconcileContext<'_>,
) -> Result<Option<StagedTreeOverlay>> {
    if !ctx.allow_window_commit || ctx.deferred_window_changes.is_empty() {
        return Ok(None);
    }
    let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
    let cur_token = coord
        .db
        .get_drive(ctx.drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != ctx.expected_token_before {
        return Ok(None);
    }
    let preview_input = ctx.deferred_window_changes.clone();
    let (overlay, _, _, _) = coord
        .db
        .run_blocking(move |db| stage_window_changes(&db, preview_input))
        .await?;
    Ok(Some(overlay))
}

async fn reconcile_single_window_task(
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
    let (ok, rep, pd) = match Box::pin(coord.run_task_full_sync_body_inner(
        t.clone(),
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
                format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
            );
            (false, None, None)
        }
    };
    Ok((ok, rep, pd))
}

async fn finalize_deferred_window_commit(
    coord: &SyncCoordinator,
    lock: &tokio::sync::Mutex<()>,
    ctx: TreeWindowReconcileContext<'_>,
    reconcile_all_ok: bool,
) -> Result<()> {
    if !ctx.allow_window_commit
        || (ctx.deferred_window_changes.is_empty() && ctx.pending_window_token.is_none())
    {
        return Ok(());
    }
    if reconcile_all_ok {
        let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
        let _ = commit_deferred_window_changes_cas_locked(
            coord,
            ctx.drive_id,
            ctx.drive_name,
            ctx.expected_token_before,
            ctx.deferred_window_changes,
            ctx.pending_window_token,
        )
        .await?;
        coord.clear_token_deferral(ctx.drive_id);
        return Ok(());
    }

    let prev_deferrals =
        coord.consecutive_token_deferral_count(ctx.drive_id, ctx.expected_token_before);
    if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
        let _ = commit_deferred_window_changes_cas_locked(
            coord,
            ctx.drive_id,
            ctx.drive_name,
            ctx.expected_token_before,
            ctx.deferred_window_changes,
            ctx.pending_window_token,
        )
        .await?;
        coord.clear_token_deferral(ctx.drive_id);
        coord.emit_log(
            "ERROR",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期在游标 {} 已连续暂缓 {} 次仍存在对账错误，达到暂缓上限，本次强制提交窗口变更并推进游标至 {} 以防永久阻塞",
                ctx.drive_name,
                ctx.expected_token_before,
                prev_deferrals,
                ctx.pending_window_token.unwrap_or(ctx.expected_token_before)
            ),
        );
    } else {
        let deferral_count = coord.record_token_deferral(ctx.drive_id, ctx.expected_token_before);
        coord.emit_log(
            "WARN",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期部分任务对账失败，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐（游标 {} 已连续暂缓 {}/{} 次）",
                ctx.drive_name,
                ctx.pending_window_token.unwrap_or(ctx.expected_token_before),
                ctx.expected_token_before,
                deferral_count,
                MAX_CONSECUTIVE_TOKEN_DEFERRALS
            ),
        );
    }
    Ok(())
}

/// Caller MUST NOT hold `coord.lock_for_drive(ctx.drive_id)`.
/// Builds a read-only `StagedTreeOverlay` from `deferred_window_changes`, reconciles each healthy
/// task while keeping `drive_locks` free during disk/metadata I/O, and atomically commits both
/// `deferred_window_changes` and `pending_window_token` only after all healthy tasks succeed.
pub(super) async fn reconcile_tree_rebuild_window_with_reports(
    coord: &SyncCoordinator,
    mut ctx: TreeWindowReconcileContext<'_>,
) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
    let lock = coord.lock_for_drive(ctx.drive_id);
    let window_overlay = build_window_overlay_if_matching(coord, &lock, &ctx).await?;

    let healthy_tasks = std::mem::take(&mut ctx.healthy_tasks);
    let mut reports: Vec<SyncExecutionStats> = Vec::with_capacity(healthy_tasks.len());
    let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
    let mut reconcile_all_ok = true;

    for t in healthy_tasks {
        let (task_ok, rep, pd) = reconcile_single_window_task(
            coord,
            t,
            ctx.cfg,
            ctx.expected_token_before,
            window_overlay.as_ref(),
            ctx.parent_ctrl,
        )
        .await?;
        if !task_ok {
            reconcile_all_ok = false;
        }
        if let Some(pd) = pd {
            pending_downstream.push(pd);
        }
        if let Some(rep) = rep {
            reports.push(rep);
        }
    }

    finalize_deferred_window_commit(coord, &lock, ctx, reconcile_all_ok).await?;
    Ok((reconcile_all_ok, reports, pending_downstream))
}

/// Reconciles all provided enabled tasks against a deferred-window tree rebuild outcome,
/// keeping `drive_locks` free during Rclone barriers, mount checks, and task I/O.
pub(super) async fn reconcile_tasks_after_tree_rebuild(
    coord: &SyncCoordinator,
    drive_id: &str,
    outcome: TreeRebuildOutcome,
    tasks: Vec<SyncTask>,
    cfg: &AppConfig,
    parent_ctrl: Option<&JobControl>,
) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
    if tasks.is_empty() {
        let deferred = outcome.deferred_window_changes.clone();
        commit_deferred_window_unlocked(coord, drive_id, &outcome, deferred, parent_ctrl).await?;
        return Ok((true, Vec::new(), Vec::new()));
    }

    run_rclone_barrier_cancellable(coord, &tasks, cfg, &outcome.rclone_hints, parent_ctrl).await?;

    let (all_mounts_ok, healthy_tasks) = filter_healthy_tasks(coord, tasks, cfg).await;
    if !all_mounts_ok {
        if !outcome.deferred_window_changes.is_empty() || outcome.pending_window_token.is_some() {
            coord.emit_log(
                "WARN",
                "TreeRebuildReconcile",
                format!(
                    "网盘 '{}' 建树窗口期部分任务挂载校验失败，暂缓应用窗口变更与推进游标，待下轮增量自动补齐",
                    outcome.drive.drive_name
                ),
            );
        }
        if healthy_tasks.is_empty() {
            return Ok((false, Vec::new(), Vec::new()));
        }
    }

    let (reconcile_ok, reports, pending_downstream) = reconcile_tree_rebuild_window_with_reports(
        coord,
        TreeWindowReconcileContext {
            drive_id,
            drive_name: &outcome.drive.drive_name,
            expected_token_before: &outcome.token_before,
            deferred_window_changes: if all_mounts_ok {
                outcome.deferred_window_changes
            } else {
                Vec::new()
            },
            pending_window_token: all_mounts_ok
                .then_some(outcome.pending_window_token.as_deref())
                .flatten(),
            healthy_tasks,
            cfg,
            allow_window_commit: all_mounts_ok,
            parent_ctrl,
        },
    )
    .await?;
    Ok((all_mounts_ok && reconcile_ok, reports, pending_downstream))
}
