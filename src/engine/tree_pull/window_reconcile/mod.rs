mod commit;
mod runner;
mod task_exec;

use crate::gdrive::DriveChangeEntry;
use crate::job_control::JobControl;
use crate::models::{AppConfig, SyncTask};

pub(in crate::engine) struct TreeWindowReconcileContext<'a> {
    pub(in crate::engine) drive_id: &'a str,
    pub(in crate::engine) drive_name: &'a str,
    pub(in crate::engine) expected_token_before: &'a str,
    pub(in crate::engine) deferred_window_changes: Vec<DriveChangeEntry>,
    pub(in crate::engine) pending_window_token: Option<&'a str>,
    pub(in crate::engine) healthy_tasks: Vec<SyncTask>,
    pub(in crate::engine) cfg: &'a AppConfig,
    pub(in crate::engine) allow_window_commit: bool,
    pub(in crate::engine) parent_ctrl: Option<&'a JobControl>,
}

pub(super) use runner::{
    reconcile_post_pull_window, reconcile_tasks_after_tree_rebuild,
    reconcile_tree_rebuild_window_with_reports,
};
