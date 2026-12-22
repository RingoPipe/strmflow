mod cleanup;
mod reconcile;
mod restore;

#[derive(Debug, Default)]
pub(super) struct RollbackOutcome {
    pub(super) rename_error: Option<String>,
    pub(super) start_error: Option<String>,
}

impl RollbackOutcome {
    pub(super) fn is_ok(&self) -> bool {
        self.rename_error.is_none() && self.start_error.is_none()
    }

    pub(super) fn push_errors_into(&self, out: &mut Vec<String>) {
        if let Some(err) = &self.rename_error {
            out.push(err.clone());
        }
        if let Some(err) = &self.start_error {
            out.push(err.clone());
        }
    }
}

pub(super) struct RollbackTarget<'a> {
    pub(super) container_id: &'a str,
    pub(super) old_full_id: &'a str,
    pub(super) encoded_id: &'a str,
    pub(super) rollback_name: &'a str,
    pub(super) orig_name: &'a str,
}

pub(super) use cleanup::{cleanup_failed_replacement, cleanup_old_rollback_container};
pub(super) use reconcile::{find_untracked_replacement_id, reconcile_rollback_container};
pub(super) use restore::{restart_stopped_container, rollback_old_container};
