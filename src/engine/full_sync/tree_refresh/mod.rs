mod barrier;
mod deferred;
mod pre_sync;

use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::job_control::JobControl;
use crate::models::{AppConfig, DuplicateStrmPolicy, SyncTask, SyncTriggerMode};
use std::sync::Arc;

pub(super) use deferred::run_with_deferred_tree_outcome;
pub(super) use pre_sync::prepare_pre_sync_tree_state;

pub(super) struct PreSyncTreeState {
    pub(super) pre_sync_tree_notice: Option<String>,
    pub(super) deferred_tree_outcome: Option<TreeRebuildOutcome>,
}

pub(super) struct DeferredTreeSyncCtx<'a> {
    pub(super) task: SyncTask,
    pub(super) cfg: AppConfig,
    pub(super) mode: SyncTriggerMode,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
    pub(super) task_job_id: String,
    pub(super) task_ctrl: Arc<JobControl>,
    pub(super) pre_sync_tree_notice: Option<String>,
}
