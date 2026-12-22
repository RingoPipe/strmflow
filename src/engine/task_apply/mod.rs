#![warn(clippy::too_many_lines)]

mod breaker;
mod classify;
mod commit;
mod deletes;
mod state;
mod strm_stage;
mod transfers;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[cfg(test)]
pub(super) use state::TaskApplyTestReq;
pub(super) use state::{DeferredApprovalTelemetry, TaskDeferredTransferCtx, TaskLocalApplyOutput};

use super::incremental::PendingTaskDownstream;
#[cfg(test)]
use super::overlay::StagedTreeOverlay;
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::pool::ResolvedReadPool;
use super::{CircuitBreakerScanRequirement, SyncCoordinator};
#[cfg(test)]
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::path::PathBuf;
#[cfg(test)]
use std::sync::Arc;

impl SyncCoordinator {
    #[cfg(test)]
    pub(super) async fn apply_changes_to_task(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &StagedTreeOverlay,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let overlay = Arc::new(overlay.clone());
        let (stats, pd, maybe_batch, uploaded_nodes) = self
            .apply_changes_to_task_with_pool(req, &overlay, &mut cached_read_pool)
            .await?;
        if maybe_batch.is_some() || !uploaded_nodes.is_empty() {
            self.db
                .run_blocking_write(move |db| {
                    if let Some(batch) = maybe_batch {
                        db.save_pending_approval(&batch)?;
                    }
                    for up_node in uploaded_nodes {
                        let _ = db.upsert_node(&up_node);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok((stats, pd))
    }

    #[cfg(test)]
    pub(super) async fn apply_changes_to_task_with_pool(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &Arc<StagedTreeOverlay>,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let drive_id_owned = req.drive.drive_id.clone();
        let changes_owned = req.changes.to_vec();
        let overlay_owned = Arc::clone(overlay);
        let apply_snapshot = self
            .db
            .run_blocking(move |bdb| {
                Ok(Self::build_incremental_apply_snapshot(
                    &bdb,
                    &drive_id_owned,
                    &changes_owned,
                    &overlay_owned,
                ))
            })
            .await?;
        self.apply_changes_to_task_with_pool_snapshot(
            req,
            &apply_snapshot,
            cached_read_pool,
            None,
            None,
        )
        .await
    }

    #[cfg(test)]
    pub(super) async fn apply_changes_to_task_with_pool_snapshot(
        &self,
        req: TaskApplyTestReq<'_>,
        apply_snapshot: &IncrementalApplySnapshot,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let planned = self
            .plan_task_local_changes_snapshot(
                req.task,
                req.drive,
                req.changes,
                apply_snapshot,
                req.mode_label,
                req.dry_run,
            )
            .await?;
        let (prepared, approval_batches, uploaded_nodes) = self
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: req.task,
                    acc: req.acc,
                    drive: req.drive,
                    dry_run: req.dry_run,
                    lock_roots: None,
                    job_id,
                    task_ctrl,
                },
                planned,
                cached_read_pool,
            )
            .await?;
        let (stats, pending_downstream, actual_net_deletes, approval_telemetry) = self
            .apply_committed_task_local_changes(
                req.task,
                req.drive,
                req.cfg,
                req.dry_run,
                false,
                prepared,
            )
            .await?;
        if let Some(telemetry) = approval_telemetry {
            self.emit_deferred_approval_telemetry(&[telemetry]);
        }
        if !req.dry_run && actual_net_deletes > 0 {
            self.record_task_deletes(&req.task.id, actual_net_deletes)
                .await?;
        }
        Ok((
            stats,
            pending_downstream,
            approval_batches.into_iter().next(),
            uploaded_nodes,
        ))
    }

    /// Pre-commit planning and guard phase (run under per-task `strm_dir_locks`):
    /// classifies changes, pre-validates eligible STRM create targets, evaluates the delete
    /// circuit breaker against SQLite history, and stages metadata transfers without mutating
    /// local STRM files or recording delete-ledger entries.
    pub(super) async fn plan_task_local_changes_snapshot(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        mode_label: &str,
        dry_run: bool,
    ) -> Result<TaskLocalApplyOutput> {
        Box::pin(commit::plan_task_local_changes_snapshot(
            self,
            task,
            drive,
            changes,
            apply_snapshot,
            mode_label,
            dry_run,
        ))
        .await
    }

    /// Pre-commit deferred metadata transfers (run OUTSIDE `strm_dir_locks`):
    /// downloads metadata into a temp staging directory and uploads queued metadata before CAS
    /// commit without mutating final local target paths or SQLite `pending_approvals`.
    pub(super) async fn run_task_pre_commit_transfers(
        &self,
        ctx: TaskDeferredTransferCtx<'_>,
        local_out: TaskLocalApplyOutput,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        TaskLocalApplyOutput,
        Vec<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        Box::pin(transfers::run_task_pre_commit_transfers(
            self,
            ctx,
            local_out,
            cached_read_pool,
        ))
        .await
    }

    pub(super) fn emit_deferred_approval_telemetry(&self, items: &[DeferredApprovalTelemetry]) {
        commit::emit_deferred_approval_telemetry(self, items);
    }

    /// Local filesystem apply phase (run under per-task `strm_dir_locks` before atomic CAS
    /// commit): executes local deletes (unless `skip_local_deletes` is set on a deferred window),
    /// then deferred STRM creates, then moves staged metadata downloads into place, and returns
    /// actual net STRM deletes plus deferred approval telemetry so the caller only emits approval
    /// logs/metrics after SQLite actually persists `pending_approvals`.
    pub(super) async fn apply_committed_task_local_changes(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        cfg: &AppConfig,
        dry_run: bool,
        skip_local_deletes: bool,
        local_out: TaskLocalApplyOutput,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        usize,
        Option<DeferredApprovalTelemetry>,
    )> {
        Box::pin(commit::apply_committed_task_local_changes(
            self,
            task,
            drive,
            cfg,
            dry_run,
            skip_local_deletes,
            local_out,
        ))
        .await
    }

    pub(super) fn dedupe_and_prune_strm_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
        breaker::dedupe_and_prune_strm_roots(roots)
    }

    pub(super) async fn count_existing_strms_for_breaker(
        scan_req: CircuitBreakerScanRequirement,
        recent_net_deletes: usize,
        raw_roots: Vec<PathBuf>,
    ) -> Result<usize> {
        breaker::count_existing_strms_for_breaker(scan_req, recent_net_deletes, raw_roots).await
    }
}
