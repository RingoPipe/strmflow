use super::cas_commit::{
    finalize_live_incremental_commit, verify_token_matches_before_apply, LiveCommitInputs,
};
use super::deferral::{evaluate_post_apply_deferral, strip_unpersisted_deferred_approvals};
use crate::engine::helpers::count_retryable_apply_errors;
use crate::engine::incremental::{
    downstream, snapshot, task_plan, IncrementalRunCtx, IncrementalSyncOutcome,
    IncrementalSyncStatus, PendingTaskDownstream, StagedIncrementalWindow,
};
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use anyhow::Result;
use tokio::sync::OwnedMutexGuard;

pub(in crate::engine::incremental) async fn execute_incremental_cas_attempt(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
    inc_guard: &mut Option<OwnedMutexGuard<()>>,
    mut window: StagedIncrementalWindow,
) -> Result<Option<IncrementalSyncOutcome>> {
    let effective_ctrl_ref = ctx.ctrl_ref();
    let monitor_prefixes =
        snapshot::collect_enabled_task_monitor_prefixes(&window.drive.drive_name, ctx.tasks);

    // Strict lock ordering: acquire `drive_locks` briefly for snapshot without holding `strm_dir_locks`.
    let Some(apply_snapshot) = ({
        let _drive_guard = lock_mutex_cancellable(lock, effective_ctrl_ref).await?;
        snapshot::build_cas_apply_snapshot(
            coord,
            ctx.drive_id,
            &window.base_token,
            &mut window.resolved_changes,
            &mut window.overlay,
            monitor_prefixes,
        )
        .await?
    }) else {
        return Ok(None);
    };

    // Pre-commit planning, circuit-breaker evaluation, and deferred metadata transfers.
    let pre_commit =
        task_plan::plan_incremental_tasks_before_commit(coord, ctx, &window, &apply_snapshot)
            .await?;

    let pre_commit_retryable_errors: usize = pre_commit
        .planned_tasks
        .iter()
        .map(|pt| count_retryable_apply_errors(&pt.local_out.stats))
        .sum();
    if pre_commit_retryable_errors > 0 {
        window.defer_token_advance = true;
    }

    let prev_deferrals = if !ctx.dry_run {
        coord.consecutive_token_deferral_count(ctx.drive_id, &window.base_token)
    } else {
        0
    };
    let force_advance_on_cap = !ctx.dry_run
        && window.defer_token_advance
        && prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS;
    if force_advance_on_cap {
        window.defer_token_advance = false;
    }

    // Verify `cur_token == window.base_token` under `drive_locks` (without holding
    // `strm_dir_locks`) before executing any destructive local deletes.
    if !verify_token_matches_before_apply(coord, ctx, lock, &window.base_token).await? {
        return Ok(None);
    }

    #[cfg(test)]
    if let Some(notify) = coord.test_post_token_check_notify.lock().clone() {
        notify.notify_one();
    }

    let skip_local_deletes = !ctx.dry_run && window.defer_token_advance;
    let mut agg = task_plan::apply_committed_incremental_tasks(
        coord,
        ctx,
        &window,
        pre_commit.planned_tasks,
        skip_local_deletes,
    )
    .await?;

    let deferral = evaluate_post_apply_deferral(
        ctx.dry_run,
        &mut window,
        pre_commit_retryable_errors,
        prev_deferrals,
        force_advance_on_cap,
        &agg.all_reports,
    );
    if !ctx.dry_run && window.defer_token_advance {
        strip_unpersisted_deferred_approvals(&mut agg);
    }

    let suppress_side_effects = deferral.suppress_deferred_retry_side_effects;
    let forced_cap = deferral.force_advance_on_cap;
    if !ctx.dry_run
        && !finalize_live_incremental_commit(
            coord,
            ctx,
            lock,
            &mut window,
            LiveCommitInputs {
                uploaded_meta_nodes: pre_commit.uploaded_meta_nodes,
                pending_approval_batches: pre_commit.pending_approval_batches,
                deferral,
            },
            &mut agg,
        )
        .await?
    {
        return Ok(None);
    }

    // Release `drive_incremental_locks` before deferred Rclone/Alist and downstream dispatch.
    drop(inc_guard.take());

    if !suppress_side_effects {
        let pending_downstream: Vec<PendingTaskDownstream> = if forced_cap {
            // The initial deferred attempt already dispatched Rclone/Alist refreshes for
            // this delta window; only forward genuinely new downstream events on cap exit.
            window.deferred_rclone_alist = false;
            agg.pending_downstream
                .into_iter()
                .filter(|pd| !pd.downstream_events.is_empty())
                .collect()
        } else {
            agg.pending_downstream
        };
        downstream::dispatch_post_commit_incremental_notifications(
            coord,
            ctx.cfg,
            &window,
            pending_downstream,
            effective_ctrl_ref,
        )
        .await;
    }

    let status = if !ctx.dry_run && window.defer_token_advance {
        IncrementalSyncStatus::Deferred
    } else {
        IncrementalSyncStatus::Committed
    };
    Ok(Some(IncrementalSyncOutcome {
        reports: agg.all_reports,
        status,
    }))
}
