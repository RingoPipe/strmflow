mod run;
mod spawn;

use crate::job_control::JobControl;
use crate::models::{DuplicateStrmPolicy, SyncTriggerMode};
use std::sync::Arc;

#[cfg(test)]
pub(super) use run::run_task_full_sync_core_unmetered;
pub(super) use run::run_task_full_sync_with_policy_and_control;
pub(super) use spawn::spawn_task_run;

#[cfg(test)]
pub(in crate::engine) struct FullSyncLockedReq<'a> {
    pub(in crate::engine) task_id: &'a str,
    pub(in crate::engine) mode: SyncTriggerMode,
    pub(in crate::engine) refresh_cloud_tree_first: bool,
    pub(in crate::engine) dry_run: bool,
    pub(in crate::engine) duplicate_policy: DuplicateStrmPolicy,
    pub(in crate::engine) mode_override: Option<&'a str>,
    pub(in crate::engine) skip_empty_history: bool,
}

pub(super) struct FullSyncCoreArgs<'a> {
    pub(super) task_id: &'a str,
    pub(super) mode: SyncTriggerMode,
    pub(super) refresh_cloud_tree_first: bool,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
    pub(super) existing_job: Option<(String, Arc<JobControl>)>,
}
