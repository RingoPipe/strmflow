#![warn(clippy::too_many_lines)]

mod finalize;
mod local_meta;
mod local_scan;
mod mappings;
mod meta_transfer;
mod metrics;
mod orphan;
mod runner;
mod snapshot;
mod state;
mod tree_reconcile;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[cfg(test)]
pub(super) use local_scan::build_full_local_oversized_meta_item_key;
pub(super) use metrics::record_full_sync_metrics;
pub(super) use state::FullSyncBodyArgs;
#[cfg(test)]
pub(super) use state::{LocalOnlyMetaItem, OrphanScanResult, PreloadedSubtree};

use super::incremental::PendingTaskDownstream;
use super::overlay::StagedTreeOverlay;
use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
#[cfg(test)]
use crate::path_utils::PathLookupSet;
use anyhow::Result;
#[cfg(test)]
use state::{FullSyncRules, FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot};
#[cfg(test)]
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

impl SyncCoordinator {
    /// Core full sync body.
    /// When `drive_lock_held` is false:
    /// - Acquires `strm_dir_locks` for `task.strm_output_dir` BEFORE any `drive_locks` acquisition
    ///   and holds it across the snapshot read, local disk scan/writes, orphan cleanup, and short
    ///   SQLite commits (serializing local disk writers without blocking `drive_locks`).
    /// - Acquires `drive_locks` ONLY for:
    ///   1) a short initial SQLite snapshot read (drive, account, and subtree nodes — optionally
    ///      applying an in-memory `window_overlay` when `start_page_token` matches), and
    ///   2) short SQLite commits (uploaded nodes, pending approval batch, task status/history).
    ///
    /// This keeps `drive_locks` free during `FullLocal` disk scans, `FullTree` reconciliation,
    /// pooled metadata transfers, and orphan cleanups.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_task_full_sync_body_inner(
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
        drive_lock_held: bool,
        window_overlay: Option<(&str, &StagedTreeOverlay)>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let t0 = Instant::now();
        let existing_ctrl = existing_job.as_ref().map(|(_, ctrl)| Arc::clone(ctrl));
        let run_result = Box::pin(self.run_task_full_sync_body_unmetered(FullSyncBodyArgs {
            task,
            cfg,
            mode,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            existing_job,
            pre_sync_tree_notice,
            drive_lock_held,
            window_overlay,
        }))
        .await;

        record_full_sync_metrics(
            mode,
            dry_run,
            match &run_result {
                Ok((stats, _, was_cancelled)) => Ok((stats, *was_cancelled)),
                Err(err) => Err(err),
            },
            existing_ctrl.as_deref(),
            t0.elapsed().as_secs_f64(),
        );

        run_result.map(|(stats, pending_downstream, _)| (stats, pending_downstream))
    }

    pub(super) async fn run_task_full_sync_body_unmetered(
        &self,
        args: FullSyncBodyArgs<'_>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>, bool)> {
        Box::pin(runner::run_full_sync_body_unmetered(self, args)).await
    }

    #[cfg(test)]
    pub(super) fn scan_orphan_files_blocking(
        roots: &[(PathBuf, String)],
        expected_strms: &PathLookupSet,
        expected_metas: &PathLookupSet,
        meta_exts: &HashSet<String>,
        ctrl: &JobControl,
    ) -> (state::OrphanScanResult, bool) {
        orphan::scan_orphan_files_blocking(roots, expected_strms, expected_metas, meta_exts, ctrl)
    }

    #[cfg(test)]
    pub(super) fn populate_folder_id_cache(
        folder_id_cache: &mut HashMap<String, Option<String>>,
        mapping_cloud_path: &str,
        preloaded: &PreloadedSubtree,
    ) {
        snapshot::populate_folder_id_cache(folder_id_cache, mapping_cloud_path, preloaded);
    }
}
