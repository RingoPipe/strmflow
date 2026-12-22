use super::super::helpers::count_retryable_apply_errors;
use super::super::locks::lock_mutex_cancellable;
use super::super::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use super::{
    downstream, snapshot, task_plan, IncrementalRunCtx, IncrementalSyncOutcome,
    IncrementalSyncStatus, PendingTaskDownstream, StagedIncrementalWindow, TaskApplyAggregate,
};
use crate::models::*;
use anyhow::Result;
use tokio::sync::OwnedMutexGuard;

fn strip_unpersisted_deferred_approvals(agg: &mut TaskApplyAggregate) {
    // Pending approval batches are discarded when deferring cursor advance; strip
    // unpersisted approval IDs and alert broadcasts so history and notifications stay
    // consistent with SQLite `pending_approvals`.
    for rep in &mut agg.all_reports {
        rep.pending_approval_id = None;
    }
    for (_, rep) in &mut agg.task_updates {
        rep.pending_approval_id = None;
    }
    for pd in &mut agg.pending_downstream {
        pd.extra_broadcasts.clear();
        pd.stats.pending_approval_id = None;
    }
    agg.pending_downstream
        .retain(|pd| !pd.downstream_events.is_empty());
}

fn log_and_record_deferral_outcome(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    force_advance_on_cap: bool,
    prev_deferrals: usize,
    retryable_apply_errors: usize,
) {
    if force_advance_on_cap {
        coord.clear_token_deferral(ctx.drive_id);
        coord.emit_log(
            "ERROR",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 在游标 {} 已连续暂缓 {} 次仍存在 {} 项错误或未解析孤儿节点，达到暂缓上限，本次强制提交目录树变更并推进游标至 {} 以防永久阻塞（请排查失败文件并按需执行全量对账）",
                window.drive.drive_name,
                window.base_token,
                prev_deferrals,
                retryable_apply_errors,
                window.new_token
            ),
        );
    } else if window.defer_token_advance {
        let deferral_count = coord.record_token_deferral(ctx.drive_id, &window.base_token);
        let repeat_note = if deferral_count >= 2 {
            format!(
                "（同一游标 {} 已连续暂缓 {} 次，上限 {} 次）",
                window.base_token, deferral_count, MAX_CONSECUTIVE_TOKEN_DEFERRALS
            )
        } else {
            String::new()
        };
        coord.emit_log(
            "WARN",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 本轮增量同步存在 {} 项可重试错误或未解析孤儿节点，已暂缓推进游标与提交目录树变更，保持在 {} 等待下轮重试{}",
                window.drive.drive_name,
                retryable_apply_errors,
                window.base_token,
                repeat_note
            ),
        );
    } else {
        coord.clear_token_deferral(ctx.drive_id);
    }
}

pub(super) async fn commit_incremental_batch_cas(
    coord: &SyncCoordinator,
    drive_id: &str,
    window: &mut StagedIncrementalWindow,
    uploaded_meta_nodes: Vec<CloudNode>,
    pending_approval_batches: Vec<PendingApprovalBatch>,
    delete_events: Vec<crate::db::IncrementalDeleteEvent>,
) -> Result<bool> {
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != window.base_token {
        return Ok(false);
    }
    let defer_token_advance = window.defer_token_advance;
    let (ordered_upserts, deleted_dir_ids, deleted_file_ids, token_opt, approvals, del_events) =
        if defer_token_advance {
            // Keep `gd_nodes` deletes, `start_page_token`, and unpersisted approvals deferred
            // at `base_token`, while persisting `uploaded_meta_nodes` already sent to Google
            // Drive and `delete_events` for local STRM deletes that already executed on disk.
            (
                uploaded_meta_nodes,
                Vec::new(),
                Vec::new(),
                None,
                Vec::new(),
                delete_events,
            )
        } else {
            let mut overlay = std::mem::take(&mut window.overlay);
            for up_node in uploaded_meta_nodes {
                overlay.upsert(up_node);
            }
            (
                overlay.ordered_upserts(),
                overlay.deleted_dir_ids,
                overlay.deleted_file_ids,
                Some(window.new_token.clone()),
                pending_approval_batches,
                delete_events,
            )
        };
    if defer_token_advance && ordered_upserts.is_empty() && del_events.is_empty() {
        return Ok(true);
    }
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking_write(move |db| {
            let side_effects = crate::db::IncrementalCommitSideEffects {
                pending_approvals: &approvals,
                delete_events: &del_events,
            };
            db.commit_incremental_batch(
                &drive_id_owned,
                &ordered_upserts,
                &deleted_dir_ids,
                &deleted_file_ids,
                token_opt.as_deref(),
                &side_effects,
            )
        })
        .await?;
    Ok(true)
}

struct DeferralDecision {
    force_advance_on_cap: bool,
    prev_deferrals: usize,
    retryable_apply_errors: usize,
    suppress_deferred_retry_side_effects: bool,
}

struct LiveCommitInputs {
    uploaded_meta_nodes: Vec<CloudNode>,
    pending_approval_batches: Vec<PendingApprovalBatch>,
    deferral: DeferralDecision,
}

async fn finalize_live_incremental_commit(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
    window: &mut StagedIncrementalWindow,
    inputs: LiveCommitInputs,
    agg: &mut TaskApplyAggregate,
) -> Result<bool> {
    let LiveCommitInputs {
        uploaded_meta_nodes,
        pending_approval_batches,
        deferral,
    } = inputs;
    // Local filesystem apply has already run; acquire `drive_locks` non-cancellably
    // so cancellation does not leave disk mutations uncommitted.
    let committed = {
        let _drive_guard = lock.lock().await;
        commit_incremental_batch_cas(
            coord,
            ctx.drive_id,
            window,
            uploaded_meta_nodes,
            pending_approval_batches,
            std::mem::take(&mut agg.delete_events),
        )
        .await?
    };
    if !committed {
        return Ok(false);
    }

    let approvals_persisted = !window.defer_token_advance;
    if approvals_persisted && !agg.approval_telemetry.is_empty() {
        coord.emit_deferred_approval_telemetry(&agg.approval_telemetry);
    }

    if !agg.task_updates.is_empty() {
        if let Err(e) = task_plan::persist_incremental_task_updates(
            coord,
            std::mem::take(&mut agg.task_updates),
            deferral.suppress_deferred_retry_side_effects,
        )
        .await
        {
            tracing::error!(
                drive_id = %ctx.drive_id,
                error = %e,
                "Failed to persist post-commit incremental task status updates"
            );
        }
    }

    log_and_record_deferral_outcome(
        coord,
        ctx,
        window,
        deferral.force_advance_on_cap,
        deferral.prev_deferrals,
        deferral.retryable_apply_errors,
    );
    if !deferral.suppress_deferred_retry_side_effects {
        downstream::emit_incremental_completion_events(
            coord,
            ctx.drive_id,
            &window.drive.drive_name,
            ctx.trigger_source,
            &agg.all_reports,
            approvals_persisted,
        );
    }
    Ok(true)
}

async fn verify_token_matches_before_apply(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
    base_token: &str,
) -> Result<bool> {
    if ctx.dry_run {
        return Ok(true);
    }
    let _drive_guard = lock_mutex_cancellable(lock, ctx.ctrl_ref()).await?;
    let cur_token = coord
        .db
        .get_drive(ctx.drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    Ok(cur_token == base_token)
}

fn evaluate_post_apply_deferral(
    dry_run: bool,
    window: &mut StagedIncrementalWindow,
    pre_commit_retryable_errors: usize,
    prev_deferrals: usize,
    mut force_advance_on_cap: bool,
    reports: &[SyncExecutionStats],
) -> DeferralDecision {
    let post_apply_retryable_errors: usize = reports.iter().map(count_retryable_apply_errors).sum();
    let new_post_apply_retryable_errors =
        post_apply_retryable_errors.saturating_sub(pre_commit_retryable_errors);
    if !dry_run && new_post_apply_retryable_errors > 0 && !force_advance_on_cap {
        if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
            force_advance_on_cap = true;
            window.defer_token_advance = false;
        } else {
            window.defer_token_advance = true;
        }
    }
    let suppress_deferred_retry_side_effects =
        !dry_run && window.defer_token_advance && prev_deferrals >= 1;
    DeferralDecision {
        force_advance_on_cap,
        prev_deferrals,
        retryable_apply_errors: post_apply_retryable_errors,
        suppress_deferred_retry_side_effects,
    }
}

pub(super) async fn execute_incremental_cas_attempt(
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
