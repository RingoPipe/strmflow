mod downstream;
mod guards;
mod persist;

use super::super::incremental::PendingTaskDownstream;
use super::super::SyncCoordinator;
use super::state::{FullSyncRunCtx, FullSyncRunState};
use crate::models::{AppConfig, SyncExecutionStats, SyncTask};
use anyhow::Result;

pub(super) async fn finalize_full_sync_run(
    coord: &SyncCoordinator,
    task: &mut SyncTask,
    cfg: AppConfig,
    ctx: &FullSyncRunCtx<'_>,
    mut state: FullSyncRunState,
) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
    guards::handle_post_sync_guards_and_approvals(coord, task, ctx, &mut state).await?;

    let stats = state.stats;
    if ctx.dry_run {
        return Ok((stats, None));
    }

    if !ctx.skip_empty_history || persist::has_effective_activity(&stats) {
        persist::persist_full_sync_status_and_events(coord, task, ctx, state.was_cancelled, &stats)
            .await?;
    }

    let pending_downstream = downstream::build_full_sync_downstream(
        coord,
        task,
        cfg,
        &stats,
        state.scanned_roots,
        state.downstream_events,
        state.extra_broadcasts,
    )
    .await;
    Ok((stats, pending_downstream))
}
