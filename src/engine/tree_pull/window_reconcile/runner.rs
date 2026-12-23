use super::super::super::incremental::PendingTaskDownstream;
use super::super::super::SyncCoordinator;
use super::super::{select_affected_tasks_for_window_changes, TreeRebuildOutcome};
use super::commit::{
    build_window_overlay_if_matching, commit_deferred_window_unlocked,
    finalize_deferred_window_commit,
};
use super::task_exec::{
    filter_healthy_tasks, reconcile_single_window_task, run_rclone_barrier_cancellable,
};
use super::TreeWindowReconcileContext;
use crate::job_control::JobControl;
use crate::models::{AppConfig, SyncExecutionStats, SyncTask};
use anyhow::Result;

pub(in crate::engine::tree_pull) async fn reconcile_post_pull_window(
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

/// Caller MUST NOT hold `coord.lock_for_drive(ctx.drive_id)`.
/// Builds a read-only `StagedTreeOverlay` from `deferred_window_changes`, reconciles each healthy
/// task while keeping `drive_locks` free during disk/metadata I/O, and atomically commits both
/// `deferred_window_changes` and `pending_window_token` only after all healthy tasks succeed.
pub(in crate::engine::tree_pull) async fn reconcile_tree_rebuild_window_with_reports(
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
pub(in crate::engine::tree_pull) async fn reconcile_tasks_after_tree_rebuild(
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
