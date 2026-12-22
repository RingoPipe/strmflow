mod apply_commit;
mod downstream;
mod fetch_stage;
mod resolve_pass;
mod snapshot;
mod task_plan;
#[cfg(test)]
mod tests;

pub(super) use downstream::{PendingBroadcast, PendingTaskDownstream};
pub(super) use snapshot::StagedChange;
use snapshot::{
    IncrementalRunCtx, IncrementalSyncOutcome, IncrementalSyncStatus, IncrementalTaskTarget,
    IncrementalWindowOutcome, Pass1StagedBatch, Pass3ResolvedBatch, PlannedIncrementalTask,
    PreCommitTaskPlanAggregate, StagedIncrementalWindow, TaskApplyAggregate,
};

use super::locks::lock_mutex_owned_cancellable;
#[cfg(test)]
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use super::SyncCoordinator;
#[cfg(test)]
use crate::db::BlockingReadDb;
#[cfg(test)]
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{bail, Result};
use std::time::Instant;

fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

/// Result of post-mutation reconciliation for a drive after File Manager cloud writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    /// Cloud mutations were committed to SQLite (via Changes API catchup or bulk tree rebuild).
    Committed,
    /// Drive is tokenized and incremental sync deferred advancing `start_page_token` (e.g.
    /// retryable apply errors). `gd_nodes` remains aligned at `base_token` and Rclone refresh
    /// was already dispatched on attempt 1; callers must not mutate `gd_nodes` or re-send Rclone hints.
    Deferred,
    /// Drive is tokenized and incremental sync did not commit (e.g. `changes.list` eventual
    /// consistency lag, mount health abort, or CAS retry exhaustion). Single-writer sync
    /// ownership is preserved: callers must not mutate `gd_nodes` so the next incremental sync
    /// atomically reconciles `gd_nodes`, `.strm`, metadata, and Emby.
    FallbackRequired,
    /// Drive has no `start_page_token` (or does not exist), so the caller must run its locked
    /// SQLite `gd_nodes` fallback and Rclone refresh hints directly.
    Untokenized,
}

impl ReconcileOutcome {
    /// Returns `true` only when the drive is untokenized and the caller should execute its
    /// locked SQLite `gd_nodes` fallback directly.
    pub fn should_write_sqlite_fallback(self) -> bool {
        matches!(self, Self::Untokenized)
    }
}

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
        const BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD: usize = 500;

        let drive_id = drive_id.trim();
        if drive_id.is_empty() {
            return Ok(ReconcileOutcome::Untokenized);
        }
        let Some(drive) = self.db.get_drive(drive_id).await? else {
            return Ok(ReconcileOutcome::Untokenized);
        };
        if drive.start_page_token.trim().is_empty() {
            return Ok(ReconcileOutcome::Untokenized);
        }
        if mutated_count == 0 {
            return Ok(ReconcileOutcome::Committed);
        }

        if mutated_count >= BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD && drive.is_team_drive {
            return downstream::reconcile_bulk_shared_drive_mutation(
                self,
                &drive,
                trigger_source,
                mutated_count,
            )
            .await;
        }

        let outcome = run_drive_incremental_sync_with_outcome(
            self,
            drive_id,
            trigger_source,
            false,
            None,
            None,
        )
        .await?;
        match outcome.status {
            IncrementalSyncStatus::Committed => Ok(ReconcileOutcome::Committed),
            IncrementalSyncStatus::Deferred => Ok(ReconcileOutcome::Deferred),
            IncrementalSyncStatus::EmptyChanges
            | IncrementalSyncStatus::MountHealthAborted
            | IncrementalSyncStatus::CasExhausted => Ok(ReconcileOutcome::FallbackRequired),
        }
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

async fn run_drive_incremental_sync_with_outcome(
    coord: &SyncCoordinator,
    drive_id: &str,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> Result<IncrementalSyncOutcome> {
    let t0 = Instant::now();
    let result = run_drive_incremental_sync_with_job_inner(
        coord,
        drive_id,
        trigger_source,
        dry_run,
        existing_job_id,
        parent_ctrl,
    )
    .await;

    if !dry_run {
        let outcome = match &result {
            Ok(sync_out) => {
                if sync_out.reports.iter().any(|r| !r.errors.is_empty()) {
                    "error"
                } else {
                    "success"
                }
            }
            Err(err) => {
                if parent_ctrl.is_some_and(|c| c.is_cancelled()) || is_cancelled_error(err) {
                    "cancelled"
                } else {
                    "error"
                }
            }
        };
        crate::metrics::record_sync_run("incremental", outcome, t0.elapsed().as_secs_f64());
    }

    result
}

async fn run_drive_incremental_sync_with_job_inner(
    coord: &SyncCoordinator,
    drive_id: &str,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> Result<IncrementalSyncOutcome> {
    if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
        bail!("任务已取消");
    }
    let (initial_drive, tasks, cfg) =
        fetch_stage::load_initial_incremental_context(coord, drive_id).await?;
    if !dry_run {
        if let Some(mount_errs) = fetch_stage::check_incremental_mount_health(
            coord,
            &initial_drive,
            &tasks,
            &cfg,
            trigger_source,
        )
        .await
        {
            return Ok(IncrementalSyncOutcome {
                reports: mount_errs,
                status: IncrementalSyncStatus::MountHealthAborted,
            });
        }
    }
    let (_inc_job, inc_job_id, effective_ctrl) = fetch_stage::setup_incremental_job(
        coord,
        &initial_drive,
        trigger_source,
        dry_run,
        existing_job_id,
        parent_ctrl,
    );
    let effective_ctrl_ref = effective_ctrl.as_deref();

    // Dry runs never mutate local files or SQLite state and must not acquire exclusive locks.
    let mut inc_guard = if !dry_run {
        let inc_lock = coord.incremental_lock_for_drive(drive_id);
        Some(lock_mutex_owned_cancellable(inc_lock, effective_ctrl_ref).await?)
    } else {
        None
    };
    let lock = coord.lock_for_drive(drive_id);

    let run_ctx = IncrementalRunCtx {
        drive_id,
        tasks: &tasks,
        cfg: &cfg,
        trigger_source,
        dry_run,
        inc_job_id: inc_job_id.as_deref(),
        effective_ctrl: effective_ctrl.as_ref(),
    };

    const MAX_CAS_ATTEMPTS: usize = 3;
    for _attempt in 0..MAX_CAS_ATTEMPTS {
        let window =
            match fetch_stage::fetch_and_stage_incremental_window(coord, &run_ctx, &lock).await? {
                IncrementalWindowOutcome::Retry => continue,
                IncrementalWindowOutcome::Done(reports) => {
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::EmptyChanges,
                    });
                }
                IncrementalWindowOutcome::Overflow { drive_name, err } => {
                    // Release `drive_incremental_locks` BEFORE two-phase lockless full-tree pull.
                    drop(inc_guard.take());
                    let reports = downstream::handle_incremental_backlog_overflow(
                        coord,
                        &run_ctx,
                        &drive_name,
                        &err,
                    )
                    .await?;
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::Committed,
                    });
                }
                IncrementalWindowOutcome::Ready(w) => *w,
            };

        if let Some(outcome) = apply_commit::execute_incremental_cas_attempt(
            coord,
            &run_ctx,
            &lock,
            &mut inc_guard,
            window,
        )
        .await?
        {
            return Ok(outcome);
        }
    }

    drop(inc_guard.take());
    coord.emit_log(
        "WARN",
        trigger_source,
        format!(
            "网盘 '{}' 增量同步因并发游标更新连续重试 {} 次仍未提交，本次暂缓退出，待下轮同步自动追平",
            initial_drive.drive_name, MAX_CAS_ATTEMPTS
        ),
    );
    Ok(IncrementalSyncOutcome {
        reports: Vec::new(),
        status: IncrementalSyncStatus::CasExhausted,
    })
}
