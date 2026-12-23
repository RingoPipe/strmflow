mod coordinator;
mod fetch;
mod orchestrator;
mod two_phase;
mod window_changes;
mod window_reconcile;

#[cfg(test)]
pub(super) use window_reconcile::TreeWindowReconcileContext;

use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::models::DriveRecord;
use window_changes::{
    commit_deferred_window_changes_cas_locked, select_affected_tasks_for_window_changes,
    stage_window_changes,
};

pub(super) struct TreeRebuildOutcome {
    pub(super) drive: DriveRecord,
    pub(super) token_before: String,
    pub(super) window_change_count: usize,
    pub(super) needs_reconcile: bool,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
    pub(super) changed_paths: Vec<String>,
    pub(super) has_unresolved_delete: bool,
    pub(super) pending_window_token: Option<String>,
    pub(super) deferred_window_changes: Vec<DriveChangeEntry>,
}
