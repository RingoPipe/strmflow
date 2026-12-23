use super::deferral::{log_and_record_deferral_outcome, DeferralDecision};
use crate::engine::incremental::{
    downstream, task_plan, IncrementalRunCtx, StagedIncrementalWindow, TaskApplyAggregate,
};
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, PendingApprovalBatch};
use anyhow::Result;

pub(super) struct LiveCommitInputs {
    pub(super) uploaded_meta_nodes: Vec<CloudNode>,
    pub(super) pending_approval_batches: Vec<PendingApprovalBatch>,
    pub(super) deferral: DeferralDecision,
}

pub(in crate::engine::incremental) async fn commit_incremental_batch_cas(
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

pub(super) async fn finalize_live_incremental_commit(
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

pub(super) async fn verify_token_matches_before_apply(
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
