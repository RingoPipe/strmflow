mod classify;
mod delete;
mod upload;

#[cfg(test)]
mod tests;

use super::super::SyncCoordinator;
use super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, LocalOnlyMetaItem};
use crate::models::{PendingApprovalBatch, SyncTask};
use anyhow::Result;

pub(super) async fn reconcile_local_only_metadata(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    snapshot: &FullSyncSnapshot,
    local_only_metas: Vec<LocalOnlyMetaItem>,
    pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if state.was_cancelled || ctx.task_ctrl.is_cancelled() {
        state.was_cancelled = true;
        return Ok(());
    }
    let has_drive_and_acc = snapshot.maybe_drive.is_some() && snapshot.maybe_acc.is_some();
    let classified = classify::classify_local_only_metadata(
        task,
        ctx.rules,
        has_drive_and_acc,
        ctx.task_ctrl,
        local_only_metas,
    )
    .await?;
    if classified.cancelled {
        state.was_cancelled = true;
        return Ok(());
    }

    let pending_local_uploads =
        if let (Some(ref drive), Some(_)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) {
            upload::resolve_and_queue_local_uploads(
                coord,
                ctx,
                &drive.drive_id,
                classified.upload_candidates,
                state,
            )
            .await
        } else {
            Vec::new()
        };

    delete::delete_or_defer_local_only_metas(
        ctx.dry_run,
        ctx.task_ctrl,
        classified.local_metas_to_delete,
        pending_approval,
        state,
    )
    .await?;

    upload::preload_local_upload_bytes(ctx.task_ctrl, pending_local_uploads, state).await
}
