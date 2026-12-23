mod apply_commit;
mod downstream;
mod fetch_stage;
mod orchestrator;
mod reconcile;
mod resolve_pass;
mod snapshot;
mod task_plan;
#[cfg(test)]
mod tests;

pub(super) use downstream::{PendingBroadcast, PendingTaskDownstream};
use orchestrator::run_drive_incremental_sync_with_outcome;
pub use reconcile::ReconcileOutcome;
pub(super) use snapshot::StagedChange;
use snapshot::{
    IncrementalRunCtx, IncrementalSyncOutcome, IncrementalSyncStatus, IncrementalTaskTarget,
    IncrementalWindowOutcome, Pass1StagedBatch, Pass3ResolvedBatch, PlannedIncrementalTask,
    PreCommitTaskPlanAggregate, StagedIncrementalWindow, TaskApplyAggregate,
};

#[cfg(test)]
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use super::SyncCoordinator;
#[cfg(test)]
use crate::db::BlockingReadDb;
#[cfg(test)]
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
#[cfg(test)]
use std::time::Instant;

impl SyncCoordinator {
    #[cfg(test)]
    pub(super) fn build_incremental_apply_snapshot(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
    ) -> IncrementalApplySnapshot {
        snapshot::build_incremental_apply_snapshot(db, drive_id, changes, overlay)
    }

    #[cfg(test)]
    pub(super) fn build_incremental_apply_snapshot_with_prefixes(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &mut StagedTreeOverlay,
        monitor_prefixes: Option<&[String]>,
    ) -> IncrementalApplySnapshot {
        snapshot::build_incremental_apply_snapshot_with_prefixes(
            db,
            drive_id,
            changes,
            overlay,
            monitor_prefixes,
        )
    }

    /// Dispatches collected downstream Emby, webhook, and broadcast notifications.
    /// Caller MUST NOT hold `drive_locks`.
    pub(super) async fn dispatch_pending_downstream(&self, items: Vec<PendingTaskDownstream>) {
        downstream::dispatch_pending_downstream(self, items).await;
    }

    pub async fn run_drive_incremental_sync(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_control(drive_id, trigger_source, dry_run, None)
            .await
    }

    /// Reconciles a drive's SQLite `gd_nodes`, `start_page_token`, and local STRM libraries after
    /// File Manager cloud mutations complete.
    ///
    /// Returns `Ok(ReconcileOutcome::Untokenized)` when the drive is missing or has an empty
    /// `start_page_token` (the only case where callers may write `gd_nodes` directly),
    /// `Ok(ReconcileOutcome::Deferred)` when incremental sync deferred advancing `start_page_token`,
    /// and `Ok(ReconcileOutcome::FallbackRequired)` when incremental sync did not commit changes
    /// (empty Changes API lag while `mutated_count > 0`, mount health abort, or CAS exhaustion).
    /// On tokenized drives, callers must leave `gd_nodes` untouched so the next incremental sync
    /// reconciles `gd_nodes`, `.strm`, metadata, and Emby atomically. Runs a two-phase full-tree
    /// refresh plus per-task reconciliation for bulk Shared Drive mutations (>= 500 ops), or a
    /// locked incremental catchup otherwise, returning `Ok(ReconcileOutcome::Committed)` when
    /// committed.
    ///
    /// Caller MUST NOT hold `drive_locks`, `drive_incremental_locks`, `drive_maintenance_locks`,
    /// or `strm_dir_locks`.
    pub async fn reconcile_drive_after_cloud_mutation(
        &self,
        drive_id: &str,
        trigger_source: &str,
        mutated_count: usize,
    ) -> Result<ReconcileOutcome> {
        reconcile::reconcile_drive_after_cloud_mutation(
            self,
            drive_id,
            trigger_source,
            mutated_count,
        )
        .await
    }

    pub async fn run_drive_incremental_sync_with_control(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_job(
            drive_id,
            trigger_source,
            dry_run,
            None,
            parent_ctrl,
        )
        .await
    }

    /// Runs incremental sync for a drive while holding `drive_locks` ONLY for SQLite/STRM
    /// state mutations and cursor advancement (never across full-tree pulls, Rclone/Alist waits,
    /// or downstream Emby/webhook/broadcast dispatch).
    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    pub(super) async fn run_drive_incremental_sync_with_job(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        run_drive_incremental_sync_with_outcome(
            self,
            drive_id,
            trigger_source,
            dry_run,
            existing_job_id,
            parent_ctrl,
        )
        .await
        .map(|o| o.reports)
    }

    #[cfg(test)]
    pub(super) async fn backfill_missing_ancestors(
        &self,
        drive: &DriveRecord,
        watch_acc: &GoogleAccount,
        staged_alive: &[StagedChange],
        dry_run: bool,
        ctrl: Option<&JobControl>,
    ) -> Result<(StagedTreeOverlay, Vec<Option<String>>)> {
        resolve_pass::backfill_missing_ancestors(
            self,
            drive,
            watch_acc,
            staged_alive,
            dry_run,
            ctrl,
        )
        .await
    }

    #[cfg(test)]
    async fn resolve_staged_changes_pass3(
        &self,
        drive_id: &str,
        base_token: &str,
        overlay: &mut StagedTreeOverlay,
        staged_alive: Vec<StagedChange>,
        staged_deleted: Vec<StagedChange>,
        initial_node_ids: &[Option<String>],
    ) -> Result<Option<Pass3ResolvedBatch>> {
        resolve_pass::resolve_staged_changes_pass3(
            self,
            drive_id,
            base_token,
            overlay,
            staged_alive,
            staged_deleted,
            initial_node_ids,
        )
        .await
    }

    #[cfg(test)]
    pub(super) async fn dispatch_rclone_and_alist_refresh(
        &self,
        cfg: &AppConfig,
        rclone_hints: &[RcloneRefreshHint],
        alist_refresh_paths: &[(String, bool)],
        sync_barrier: bool,
        ctrl: Option<&JobControl>,
    ) -> Result<()> {
        downstream::dispatch_rclone_and_alist_refresh(
            self,
            cfg,
            rclone_hints,
            alist_refresh_paths,
            sync_barrier,
            ctrl,
        )
        .await
    }
}
