#![warn(clippy::too_many_lines)]

mod approval_delete;
mod approval_delete_fs;
mod approval_oversized;
mod approval_snapshot;
mod approvals;
mod artifact_cleanup;
mod meta_plan;
mod meta_stage;
mod meta_transfer;
mod orchestrate;
mod tree_refresh;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use artifact_cleanup::{
    cleanup_orphaned_strm_artifacts, collect_task_strm_roots, StrmArtifactCleanupReport,
};
pub(super) use meta_plan::StageCloudMetaItemReq;
#[cfg(test)]
pub(super) use meta_stage::StageDirGuard;
pub(super) use meta_stage::{StagedMetaDownloadBatch, META_STAGE_DIR_PREFIX};
pub(super) use meta_transfer::{MetaDownloadBatchOutcome, PendingMetaDl, StagedMetaDownloadReq};
#[cfg(test)]
pub(super) use orchestrate::FullSyncLockedReq;

#[cfg(test)]
use super::full_sync_exec::record_full_sync_metrics;
#[cfg(test)]
use super::incremental::PendingTaskDownstream;
#[cfg(test)]
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
#[cfg(test)]
use crate::models::AppConfig;
use crate::models::{
    DuplicateStrmPolicy, PendingApprovalBatch, PendingOversizedMetaItem, SyncExecutionStats,
    SyncTask, SyncTriggerMode, TaskRunStartResponse,
};
use anyhow::Result;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::time::Instant;

impl SyncCoordinator {
    /// Cleans orphaned STRM artifacts per root while holding that root's `strm_dir_locks`
    /// guard so cleanup never races with active sync temp files.
    pub async fn cleanup_orphaned_strm_artifacts_locked(
        &self,
        roots: &[PathBuf],
        ctrl: Option<Arc<JobControl>>,
    ) -> StrmArtifactCleanupReport {
        artifact_cleanup::cleanup_orphaned_strm_artifacts_locked(self, roots, ctrl).await
    }

    /// Spawns a tracked background startup task to resolve task STRM roots and clean orphaned
    /// staging directories and atomic temp files without blocking HTTP server startup.
    pub fn spawn_startup_strm_artifact_cleanup(&self, tasks: Vec<SyncTask>) -> bool {
        artifact_cleanup::spawn_startup_strm_artifact_cleanup(self, tasks)
    }

    pub async fn run_task_full_sync(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_with_policy(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            DuplicateStrmPolicy::Skip,
        )
        .await
    }

    pub async fn run_task_full_sync_with_policy(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_with_policy_and_control(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            None,
        )
        .await
    }

    pub async fn run_task_full_sync_with_policy_and_control(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<SyncExecutionStats> {
        orchestrate::run_task_full_sync_with_policy_and_control(
            self,
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            parent_ctrl,
        )
        .await
    }

    /// Spawns a sync task execution in the background and immediately returns a `job_id`.
    /// Prevents HTTP reverse-proxy timeouts (such as Cloudflare 100s 524) on long-running syncs.
    pub fn spawn_task_run(
        &self,
        task: &SyncTask,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
    ) -> Result<TaskRunStartResponse> {
        orchestrate::spawn_task_run(
            self,
            task,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
        )
    }

    /// Kept for compatibility with unit tests.
    /// Acquires `drive_locks` only for SQLite/STRM mutations and dispatches downstream outside `drive_locks`.
    #[cfg(test)]
    pub(super) async fn run_task_full_sync_locked(
        &self,
        req: FullSyncLockedReq<'_>,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_core(
            req.task_id,
            req.mode,
            req.refresh_cloud_tree_first,
            req.dry_run,
            req.duplicate_policy,
            req.mode_override,
            req.skip_empty_history,
            None,
        )
        .await
    }

    /// Full task sync orchestrator.
    /// Caller MUST NOT hold `drive_locks`.
    /// Runs mount checks, two-phase lockless tree refreshes, `PreTreeSyncCatchup`, Rclone barriers,
    /// and downstream Emby/webhook/broadcast dispatch OUTSIDE `drive_locks`, acquiring `drive_locks`
    /// ONLY for `run_task_full_sync_body_locked`.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_task_full_sync_core(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
    ) -> Result<SyncExecutionStats> {
        let t0 = Instant::now();
        let existing_ctrl = existing_job.as_ref().map(|(_, ctrl)| Arc::clone(ctrl));
        let run_result = Box::pin(orchestrate::run_task_full_sync_core_unmetered(
            self,
            orchestrate::FullSyncCoreArgs {
                task_id,
                mode,
                refresh_cloud_tree_first,
                dry_run,
                duplicate_policy,
                mode_override,
                skip_empty_history,
                existing_job,
            },
        ))
        .await;

        record_full_sync_metrics(
            mode,
            dry_run,
            match &run_result {
                Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
                Err(err) => Err(err),
            },
            existing_ctrl.as_deref(),
            t0.elapsed().as_secs_f64(),
        );

        run_result.map(|(stats, _)| stats)
    }

    /// Caller MUST hold `self.lock_for_drive(&task.drive_id)` whenever `task.drive_id` is non-empty.
    /// Performs SQLite/local STRM/metadata reconciliation and returns any downstream notifications
    /// to be dispatched AFTER `drive_locks` is dropped.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_task_full_sync_body_locked(
        &self,
        task: SyncTask,
        cfg: AppConfig,
        mode: SyncTriggerMode,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
        pre_sync_tree_notice: Option<String>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        Box::pin(self.run_task_full_sync_body_inner(
            task,
            cfg,
            mode,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            existing_job,
            pre_sync_tree_notice,
            true,
            None,
        ))
        .await
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_concurrent_meta_downloads(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        drive_id: &str,
        read_pool: &ResolvedReadPool,
        num_threads: usize,
        meta_download_cap: usize,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> MetaDownloadBatchOutcome {
        meta_transfer::run_concurrent_meta_downloads(
            self,
            pending_meta_dls,
            meta_transfer::ConcurrentMetaDownloadReq {
                drive_id,
                drive: None,
                read_pool,
                num_threads,
                meta_download_cap,
                job_id,
                task_ctrl,
            },
        )
        .await
    }

    pub(super) async fn snapshot_pending_meta_dl_parents(
        pending_meta_dls: &mut [PendingMetaDl],
    ) -> Result<()> {
        meta_transfer::snapshot_pending_meta_dl_parents(pending_meta_dls).await
    }

    pub(super) async fn download_meta_to_stage(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        req: StagedMetaDownloadReq<'_>,
    ) -> StagedMetaDownloadBatch {
        meta_transfer::download_meta_to_stage(self, pending_meta_dls, req).await
    }

    pub(super) async fn commit_staged_meta_downloads(
        batch: StagedMetaDownloadBatch,
        ctrl: Option<&JobControl>,
    ) -> MetaDownloadBatchOutcome {
        meta_transfer::commit_staged_meta_downloads(batch, ctrl).await
    }

    pub(super) async fn run_staged_meta_downloads(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        req: StagedMetaDownloadReq<'_>,
    ) -> MetaDownloadBatchOutcome {
        meta_transfer::run_staged_meta_downloads(self, pending_meta_dls, req).await
    }

    pub(super) async fn build_oversized_meta_approval_batch(
        &self,
        task: &SyncTask,
        items: Vec<PendingOversizedMetaItem>,
        dry_run: bool,
    ) -> Option<PendingApprovalBatch> {
        meta_plan::build_oversized_meta_approval_batch(self, task, items, dry_run).await
    }

    pub(super) async fn enqueue_oversized_meta_approval_if_needed(
        &self,
        task: &SyncTask,
        items: Vec<PendingOversizedMetaItem>,
        dry_run: bool,
        drive_lock_held: bool,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<Option<String>> {
        meta_plan::enqueue_oversized_meta_approval_if_needed(
            self,
            task,
            items,
            dry_run,
            drive_lock_held,
            task_ctrl,
        )
        .await
    }

    pub(super) async fn stage_or_upload_cloud_meta_item(
        req: StageCloudMetaItemReq<'_>,
        stats: &mut SyncExecutionStats,
        pending_meta_dls: &mut Vec<PendingMetaDl>,
        staged_meta_dsts: &mut HashSet<PathBuf>,
        pending_meta_ups: &mut Vec<MetaUploadItem>,
        pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
        upload_preload_budget: &mut UploadPreloadBudget,
    ) -> Option<usize> {
        meta_plan::stage_or_upload_cloud_meta_item(
            req,
            stats,
            pending_meta_dls,
            staged_meta_dsts,
            pending_meta_ups,
            pending_oversized_meta,
            upload_preload_budget,
        )
        .await
    }

    /// Claims a pending approval batch and spawns its execution in a tracked background job,
    /// returning the `job_id` immediately to avoid HTTP reverse-proxy timeouts.
    pub async fn spawn_approve_pending_batch_with_selection(
        &self,
        batch_id: &str,
        selected_keys: Option<Vec<String>>,
    ) -> Result<TaskRunStartResponse> {
        approvals::spawn_approve_pending_batch_with_selection(self, batch_id, selected_keys).await
    }

    pub async fn approve_pending_batch(&self, batch_id: &str) -> Result<SyncExecutionStats> {
        self.approve_pending_batch_with_selection(batch_id, None)
            .await
    }

    pub async fn approve_pending_batch_with_selection(
        &self,
        batch_id: &str,
        selected_keys: Option<Vec<String>>,
    ) -> Result<SyncExecutionStats> {
        approvals::approve_pending_batch_with_selection(self, batch_id, selected_keys).await
    }

    pub async fn reject_pending_batch(
        &self,
        batch_id: &str,
        mute_task_reminder: bool,
    ) -> Result<()> {
        approvals::reject_pending_batch(self, batch_id, mute_task_reminder).await
    }
}
