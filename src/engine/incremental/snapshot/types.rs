use crate::engine::incremental::downstream::PendingTaskDownstream;
use crate::engine::locks::StrmDirLockGuard;
use crate::engine::overlay::{ResolvedCloudChange, StagedTreeOverlay};
use crate::engine::task_apply::{DeferredApprovalTelemetry, TaskLocalApplyOutput};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine::incremental) enum IncrementalSyncStatus {
    Committed,
    EmptyChanges,
    MountHealthAborted,
    CasExhausted,
    Deferred,
}

pub(in crate::engine::incremental) struct IncrementalSyncOutcome {
    pub(in crate::engine::incremental) reports: Vec<SyncExecutionStats>,
    pub(in crate::engine::incremental) status: IncrementalSyncStatus,
}

pub(in crate::engine) struct StagedChange {
    pub(in crate::engine) entry: DriveChangeEntry,
    pub(in crate::engine) is_dir: bool,
    pub(in crate::engine) old_path: Option<String>,
    pub(in crate::engine) old_parent_id: String,
    pub(in crate::engine) old_name: String,
    pub(in crate::engine) old_md5: String,
    pub(in crate::engine) old_size: i64,
}

pub(in crate::engine::incremental) struct Pass1StagedBatch {
    pub(in crate::engine::incremental) coalesced_len: usize,
    pub(in crate::engine::incremental) staged_alive: Vec<StagedChange>,
    pub(in crate::engine::incremental) staged_deleted: Vec<StagedChange>,
}

pub(in crate::engine::incremental) struct Pass3ResolvedBatch {
    pub(in crate::engine::incremental) resolved_changes: Vec<ResolvedCloudChange>,
    pub(in crate::engine::incremental) orphan_alive_count: usize,
}

pub(in crate::engine::incremental) struct StagedIncrementalWindow {
    pub(in crate::engine::incremental) drive: DriveRecord,
    pub(in crate::engine::incremental) acc: GoogleAccount,
    pub(in crate::engine::incremental) base_token: String,
    pub(in crate::engine::incremental) new_token: String,
    pub(in crate::engine::incremental) overlay: StagedTreeOverlay,
    pub(in crate::engine::incremental) resolved_changes: Vec<ResolvedCloudChange>,
    pub(in crate::engine::incremental) defer_token_advance: bool,
    pub(in crate::engine::incremental) rclone_hints: Vec<RcloneRefreshHint>,
    pub(in crate::engine::incremental) alist_refresh_paths: Vec<(String, bool)>,
    pub(in crate::engine::incremental) deferred_rclone_alist: bool,
}

pub(in crate::engine::incremental) enum IncrementalWindowOutcome {
    Retry,
    Done(Vec<SyncExecutionStats>),
    Overflow {
        drive_name: String,
        err: anyhow::Error,
    },
    Ready(Box<StagedIncrementalWindow>),
}

pub(in crate::engine::incremental) struct PlannedIncrementalTask {
    pub(in crate::engine::incremental) task: SyncTask,
    pub(in crate::engine::incremental) task_roots: Vec<PathBuf>,
    pub(in crate::engine::incremental) local_out: TaskLocalApplyOutput,
}

pub(in crate::engine::incremental) struct PreCommitTaskPlanAggregate {
    pub(in crate::engine::incremental) planned_tasks: Vec<PlannedIncrementalTask>,
    pub(in crate::engine::incremental) pending_approval_batches: Vec<PendingApprovalBatch>,
    pub(in crate::engine::incremental) uploaded_meta_nodes: Vec<CloudNode>,
}

pub(in crate::engine::incremental) struct TaskApplyAggregate {
    pub(in crate::engine::incremental) all_reports: Vec<SyncExecutionStats>,
    pub(in crate::engine::incremental) pending_downstream: Vec<PendingTaskDownstream>,
    pub(in crate::engine::incremental) task_updates: Vec<(SyncTask, SyncExecutionStats)>,
    pub(in crate::engine::incremental) delete_events: Vec<crate::db::IncrementalDeleteEvent>,
    pub(in crate::engine::incremental) approval_telemetry: Vec<DeferredApprovalTelemetry>,
}

pub(in crate::engine::incremental) struct IncrementalRunCtx<'a> {
    pub(in crate::engine::incremental) drive_id: &'a str,
    pub(in crate::engine::incremental) tasks: &'a [SyncTask],
    pub(in crate::engine::incremental) cfg: &'a AppConfig,
    pub(in crate::engine::incremental) trigger_source: &'a str,
    pub(in crate::engine::incremental) dry_run: bool,
    pub(in crate::engine::incremental) inc_job_id: Option<&'a str>,
    pub(in crate::engine::incremental) effective_ctrl: Option<&'a Arc<JobControl>>,
}

impl<'a> IncrementalRunCtx<'a> {
    pub(in crate::engine::incremental) fn ctrl_ref(&self) -> Option<&JobControl> {
        self.effective_ctrl.map(|c| c.as_ref())
    }
}

pub(in crate::engine::incremental) struct IncrementalTaskTarget {
    pub(in crate::engine::incremental) task: SyncTask,
    pub(in crate::engine::incremental) fs_guard: Option<StrmDirLockGuard>,
    pub(in crate::engine::incremental) task_roots: Vec<PathBuf>,
}
