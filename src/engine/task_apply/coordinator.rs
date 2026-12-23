use super::super::incremental::PendingTaskDownstream;
use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::pool::ResolvedReadPool;
use super::super::{CircuitBreakerScanRequirement, SyncCoordinator};
use super::state::{DeferredApprovalTelemetry, TaskDeferredTransferCtx, TaskLocalApplyOutput};
use super::{breaker, commit, transfers};
use crate::models::*;
use anyhow::Result;
use std::path::PathBuf;

impl SyncCoordinator {
    /// Pre-commit planning and guard phase (run under per-task `strm_dir_locks`):
    /// classifies changes, pre-validates eligible STRM create targets, evaluates the delete
    /// circuit breaker against SQLite history, and stages metadata transfers without mutating
    /// local STRM files or recording delete-ledger entries.
    pub(in crate::engine) async fn plan_task_local_changes_snapshot(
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
    pub(in crate::engine) async fn run_task_pre_commit_transfers(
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

    pub(in crate::engine) fn emit_deferred_approval_telemetry(
        &self,
        items: &[DeferredApprovalTelemetry],
    ) {
        commit::emit_deferred_approval_telemetry(self, items);
    }

    /// Local filesystem apply phase (run under per-task `strm_dir_locks` before atomic CAS
    /// commit): executes local deletes (unless `skip_local_deletes` is set on a deferred window),
    /// then deferred STRM creates, then moves staged metadata downloads into place, and returns
    /// actual net STRM deletes plus deferred approval telemetry so the caller only emits approval
    /// logs/metrics after SQLite actually persists `pending_approvals`.
    pub(in crate::engine) async fn apply_committed_task_local_changes(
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

    pub(in crate::engine) fn dedupe_and_prune_strm_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
        breaker::dedupe_and_prune_strm_roots(roots)
    }

    pub(in crate::engine) async fn count_existing_strms_for_breaker(
        scan_req: CircuitBreakerScanRequirement,
        recent_net_deletes: usize,
        raw_roots: Vec<PathBuf>,
    ) -> Result<usize> {
        breaker::count_existing_strms_for_breaker(scan_req, recent_net_deletes, raw_roots).await
    }
}
