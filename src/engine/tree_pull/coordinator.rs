use super::super::incremental::PendingTaskDownstream;
use super::super::overlay::StagedTreeOverlay;
use super::super::SyncCoordinator;
use super::orchestrator::{pull_drive_full_tree_with_job, spawn_pull_drive_full_tree_ex};
#[cfg(test)]
use super::window_changes;
use super::window_changes::stage_window_changes;
#[cfg(test)]
use super::window_reconcile::TreeWindowReconcileContext;
use super::{two_phase, window_reconcile, TreeRebuildOutcome};
use crate::db::BlockingReadDb;
#[cfg(test)]
use crate::db::BlockingWriteDb;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;

impl SyncCoordinator {
    /// Synchronously registers the `tree_pull` ActiveJob before spawning so `/api/jobs/active`
    /// already contains the job before HTTP 200 returns. Returns `Ok(false)` if already pulling.
    pub async fn spawn_pull_drive_full_tree(&self, drive_id: &str) -> Result<bool> {
        self.spawn_pull_drive_full_tree_ex(drive_id, false).await
    }

    pub async fn spawn_pull_drive_full_tree_ex(
        &self,
        drive_id: &str,
        continue_calibrate: bool,
    ) -> Result<bool> {
        spawn_pull_drive_full_tree_ex(self, drive_id, continue_calibrate).await
    }

    pub async fn pull_drive_full_tree(&self, drive_id: &str) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_control(drive_id, None).await
    }

    pub async fn pull_drive_full_tree_with_control(
        &self,
        drive_id: &str,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        pull_drive_full_tree_with_job(self, drive_id, None, false, parent_ctrl).await
    }

    pub(in crate::engine) async fn pull_drive_full_tree_two_phase_with_control(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        defer_window_token: bool,
        maintenance_lock_held: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<TreeRebuildOutcome>> {
        two_phase::pull_drive_full_tree_two_phase_with_control(
            self,
            drive_id,
            existing_job_id,
            continue_calibrate,
            defer_window_token,
            maintenance_lock_held,
            parent_ctrl,
        )
        .await
    }

    pub(in crate::engine) fn stage_window_changes(
        db: &BlockingReadDb,
        coalesced: Vec<DriveChangeEntry>,
    ) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        stage_window_changes(db, coalesced)
    }

    /// Wave 1 compatibility shim for untouched `full_sync.rs` (migrated in Wave 3).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) async fn reconcile_tree_rebuild_window_with_control(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let (reconcile_all_ok, _reports, pending_downstream) =
            window_reconcile::reconcile_tree_rebuild_window_with_reports(
                self,
                window_reconcile::TreeWindowReconcileContext {
                    drive_id,
                    drive_name,
                    expected_token_before,
                    deferred_window_changes,
                    pending_window_token,
                    healthy_tasks,
                    cfg,
                    allow_window_commit,
                    parent_ctrl,
                },
            )
            .await?;
        Ok((reconcile_all_ok, pending_downstream))
    }

    pub(in crate::engine) async fn reconcile_tasks_after_tree_rebuild(
        &self,
        drive_id: &str,
        outcome: TreeRebuildOutcome,
        tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
        window_reconcile::reconcile_tasks_after_tree_rebuild(
            self,
            drive_id,
            outcome,
            tasks,
            cfg,
            parent_ctrl,
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::engine) async fn commit_tree_pull_window_locked(
        &self,
        drive: DriveRecord,
        t0: std::time::Instant,
        token_before: String,
        defer_window_token: bool,
        window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
    ) -> Result<TreeRebuildOutcome> {
        two_phase::commit_tree_pull_window_locked(
            self,
            drive,
            t0,
            token_before,
            defer_window_token,
            window_fetch_res,
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::engine) async fn commit_deferred_window_changes_cas_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
    ) -> Result<bool> {
        window_changes::commit_deferred_window_changes_cas_locked(
            self,
            drive_id,
            drive_name,
            expected_token_before,
            deferred_window_changes,
            pending_window_token,
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::engine) async fn reconcile_tree_rebuild_window(
        &self,
        ctx: TreeWindowReconcileContext<'_>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let (ok, _reports, pd) =
            window_reconcile::reconcile_tree_rebuild_window_with_reports(self, ctx).await?;
        Ok((ok, pd))
    }

    #[cfg(test)]
    pub(in crate::engine) fn apply_window_changes_to_db(
        db: &BlockingWriteDb,
        drive_id: &str,
        coalesced: Vec<DriveChangeEntry>,
        token_to_commit: Option<&str>,
    ) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        window_changes::apply_window_changes_to_db(db, drive_id, coalesced, token_to_commit)
    }

    #[cfg(test)]
    pub(in crate::engine) fn select_affected_tasks_for_window_changes(
        tasks: &[SyncTask],
        drive_name: &str,
        changed_paths: &[String],
        has_unresolved_delete: bool,
    ) -> Vec<SyncTask> {
        window_changes::select_affected_tasks_for_window_changes(
            tasks,
            drive_name,
            changed_paths,
            has_unresolved_delete,
        )
    }
}
