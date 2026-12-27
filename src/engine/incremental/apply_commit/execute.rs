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
use crate::engine::media_migrate::{
    reconcile_incremental_moves_before_plan, stash_incremental_removed_changes,
};
use crate::engine::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use anyhow::Result;
use std::collections::HashSet;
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

    let migrated = reconcile_incremental_moves_before_plan(
        coord,
        ctx.cfg,
        &window.drive,
        &window.resolved_changes,
        &apply_snapshot,
        ctx.dry_run,
        effective_ctrl_ref,
    )
    .await?;
    if !migrated.skip_delete_file_ids.is_empty() || !migrated.skip_delete_rel_paths.is_empty() {
        for ch in &mut window.resolved_changes {
            let skip_id = migrated.skip_delete_file_ids.contains(&ch.file_id);
            let skip_rel = ch
                .old_path
                .as_deref()
                .is_some_and(|p| migrated.skip_delete_rel_paths.contains(p));
            if skip_id || skip_rel {
                ch.old_path = None;
            }
        }
    }

    // Pre-commit planning, circuit-breaker evaluation, and deferred metadata transfers.
    let mut pre_commit =
        task_plan::plan_incremental_tasks_before_commit(coord, ctx, &window, &apply_snapshot)
            .await?;

    let pre_commit_retryable_errors: usize =
        pre_commit.planned_tasks.iter().fold(0usize, |acc, pt| {
            acc.saturating_add(count_retryable_apply_errors(&pt.local_out.stats))
        });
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
    match verify_token_matches_before_apply(coord, ctx, lock, &window.base_token).await {
        Ok(true) => {}
        Ok(false) => {
            task_plan::cleanup_planned_tasks_staged_downloads(&mut pre_commit.planned_tasks).await;
            return Ok(None);
        }
        Err(err) => {
            task_plan::cleanup_planned_tasks_staged_downloads(&mut pre_commit.planned_tasks).await;
            return Err(err);
        }
    }

    #[cfg(test)]
    if let Some(notify) = coord.test_post_token_check_notify.lock().clone() {
        notify.notify_one();
    }

    let skip_local_deletes = !ctx.dry_run && window.defer_token_advance;
    if !skip_local_deletes && !ctx.dry_run {
        let blocked_task_ids: HashSet<String> = pre_commit
            .pending_approval_batches
            .iter()
            .filter(|b| b.kind == crate::models::ApprovalBatchKind::DeleteCircuitBreaker)
            .map(|b| b.task_id.clone())
            .collect();
        if let Err(err) = stash_incremental_removed_changes(
            coord,
            ctx.cfg,
            &window.drive,
            ctx.tasks,
            &blocked_task_ids,
            &window.resolved_changes,
            &apply_snapshot,
            &migrated,
            effective_ctrl_ref,
        )
        .await
        {
            tracing::warn!(
                drive_id = %ctx.drive_id,
                error = %err,
                "Failed to stash removed changes for media migration"
            );
        }
    }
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
        if !migrated.emby_events.is_empty() {
            let emby_logs = coord
                .dispatcher
                .notify_emby_changes(
                    &ctx.cfg.emby_servers,
                    &migrated.emby_events,
                    &migrated.protected_roots,
                )
                .await;
            for line in emby_logs {
                coord.emit_log("INFO", "MediaMigrate", line);
            }
        }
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
