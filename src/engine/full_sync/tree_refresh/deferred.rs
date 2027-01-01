use super::barrier::{
    dispatch_deferred_tree_rclone_barrier, stage_trigger_window_overlay, validate_sibling_mounts,
};
use super::DeferredTreeSyncCtx;
use crate::engine::full_sync_exec::FullSyncBodyArgs;
use crate::engine::helpers::has_retryable_apply_errors;
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::models::{SyncExecutionStats, SyncTask};
use anyhow::Result;

pub(in crate::engine::full_sync) async fn run_with_deferred_tree_outcome(
    coord: &SyncCoordinator,
    ctx: DeferredTreeSyncCtx<'_>,
    outcome: TreeRebuildOutcome,
) -> Result<(SyncExecutionStats, bool)> {
    let sibling_tasks: Vec<SyncTask> = coord
        .db
        .list_tasks()
        .await?
        .into_iter()
        .filter(|t| t.enabled && t.drive_id == ctx.task.drive_id && t.id != ctx.task.id)
        .collect();

    dispatch_deferred_tree_rclone_barrier(
        coord,
        &ctx.task,
        &sibling_tasks,
        &ctx.cfg,
        &outcome.rclone_hints,
        &ctx.task_ctrl,
    )
    .await?;

    let (healthy_siblings, all_siblings_healthy) =
        validate_sibling_mounts(coord, sibling_tasks, &ctx.cfg, ctx.task_ctrl.as_ref()).await?;

    let trigger_window_overlay = stage_trigger_window_overlay(
        coord,
        &ctx.task.drive_id,
        &outcome,
        all_siblings_healthy,
        ctx.task_ctrl.as_ref(),
    )
    .await?;

    let drive_id = ctx.task.drive_id.clone();
    let (stats, pending_downstream, was_cancelled) = Box::pin(
        coord.run_task_full_sync_body_unmetered(FullSyncBodyArgs {
            task: ctx.task,
            cfg: ctx.cfg.clone(),
            mode: ctx.mode,
            dry_run: ctx.dry_run,
            duplicate_policy: ctx.duplicate_policy,
            mode_override: ctx.mode_override,
            skip_empty_history: ctx.skip_empty_history,
            existing_job: Some((ctx.task_job_id, ctx.task_ctrl.clone())),
            pre_sync_tree_notice: ctx.pre_sync_tree_notice,
            drive_lock_held: false,
            window_overlay: trigger_window_overlay
                .as_ref()
                .map(|ov| (outcome.token_before.as_str(), ov)),
        }),
    )
    .await?;

    let mut all_downstream = Vec::new();
    if let Some(pd) = pending_downstream {
        all_downstream.push(pd);
    }

    if !was_cancelled {
        let trigger_ok = !has_retryable_apply_errors(&stats);
        let allow_window_commit = all_siblings_healthy && trigger_ok;
        let has_deferred =
            !outcome.deferred_window_changes.is_empty() || outcome.pending_window_token.is_some();
        if !allow_window_commit && has_deferred {
            coord.emit_log(
                "WARN",
                "TreeRebuildReconcile",
                format!(
                    "网盘 '{}' 建树窗口期存在任务失败或挂载校验异常，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐",
                    outcome.drive.drive_name,
                    outcome
                        .pending_window_token
                        .as_deref()
                        .unwrap_or(&outcome.token_before)
                ),
            );
        }
        let (_, mut sibling_downstream) = coord
            .reconcile_tree_rebuild_window_with_control(
                &drive_id,
                &outcome.drive.drive_name,
                &outcome.token_before,
                if allow_window_commit {
                    outcome.deferred_window_changes
                } else {
                    Vec::new()
                },
                if allow_window_commit {
                    outcome.pending_window_token.as_deref()
                } else {
                    None
                },
                healthy_siblings,
                &ctx.cfg,
                allow_window_commit,
                Some(ctx.task_ctrl.as_ref()),
            )
            .await?;
        all_downstream.append(&mut sibling_downstream);
    }

    if !all_downstream.is_empty() {
        coord.dispatch_pending_downstream(all_downstream).await;
    }

    Ok((stats, was_cancelled))
}
