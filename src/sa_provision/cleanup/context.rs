use crate::job_control::JobControl;
use crate::models::{GoogleAccount, SaCleanupReport};
use crate::sa_provision::SaProvisionService;
use std::collections::HashSet;
use std::sync::Arc;

pub(super) struct CleanupJobCtx<'a> {
    pub(super) job_id: &'a str,
    pub(super) ctrl: Option<&'a Arc<JobControl>>,
}

pub(super) struct CleanupTargets<'a> {
    pub(super) ge_trimmed: &'a str,
    pub(super) is_free_group: bool,
    pub(super) is_individual_sa_mode: bool,
    pub(super) accounts: &'a [GoogleAccount],
    pub(super) emails_lower: &'a HashSet<String>,
}

pub(super) struct CleanupRunOutput<'a> {
    pub(super) failure_tracker: &'a mut CleanupFailureTracker,
    pub(super) report: &'a mut SaCleanupReport,
}

#[derive(Default)]
pub(super) struct CleanupFailureTracker {
    blocked_account_emails: HashSet<String>,
    block_all_local_sas: bool,
    block_pool_deletion: bool,
}

impl CleanupFailureTracker {
    pub(super) fn block_email(&mut self, email: &str) {
        let normalized = email.trim().to_lowercase();
        if !normalized.is_empty() {
            self.blocked_account_emails.insert(normalized);
        }
        self.block_pool_deletion = true;
    }

    pub(super) fn block_all_accounts(&mut self) {
        self.block_all_local_sas = true;
        self.block_pool_deletion = true;
    }

    pub(super) fn block_pool(&mut self) {
        self.block_pool_deletion = true;
    }

    pub(super) fn is_email_blocked(&self, email: &str) -> bool {
        self.block_all_local_sas
            || self
                .blocked_account_emails
                .contains(&email.trim().to_lowercase())
    }

    pub(super) fn blocks_pool_deletion(&self) -> bool {
        self.block_pool_deletion
            || self.block_all_local_sas
            || !self.blocked_account_emails.is_empty()
    }
}

impl CleanupJobCtx<'_> {
    pub(super) async fn is_cancelled(&self) -> bool {
        if let Some(c) = self.ctrl {
            c.wait_if_paused_or_cancelled().await
        } else {
            false
        }
    }

    pub(super) fn update_progress(
        &self,
        svc: &SaProvisionService,
        message: impl Into<String>,
        current: usize,
        total: Option<usize>,
    ) {
        if !self.job_id.is_empty() {
            svc.update_job_progress(self.job_id, message, current, total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CleanupFailureTracker;

    #[test]
    fn test_failure_tracker_normalizes_emails_and_gates_pool_deletion() {
        let mut tracker = CleanupFailureTracker::default();
        assert!(!tracker.is_email_blocked("sa@example.iam.gserviceaccount.com"));
        assert!(!tracker.blocks_pool_deletion());

        tracker.block_email("  SA@Example.IAM.gserviceaccount.com ");
        assert!(tracker.is_email_blocked("sa@example.iam.gserviceaccount.com"));
        assert!(tracker.is_email_blocked("  SA@EXAMPLE.IAM.GSERVICEACCOUNT.COM"));
        assert!(!tracker.is_email_blocked("other@example.iam.gserviceaccount.com"));
        assert!(tracker.blocks_pool_deletion());
    }

    #[test]
    fn test_failure_tracker_block_all_and_block_pool() {
        let mut pool_only = CleanupFailureTracker::default();
        pool_only.block_pool();
        assert!(pool_only.blocks_pool_deletion());
        assert!(!pool_only.is_email_blocked("sa@example.iam.gserviceaccount.com"));

        let mut all_blocked = CleanupFailureTracker::default();
        all_blocked.block_all_accounts();
        assert!(all_blocked.blocks_pool_deletion());
        assert!(all_blocked.is_email_blocked("any@example.iam.gserviceaccount.com"));
    }

    #[test]
    fn test_failure_tracker_blank_email_blocks_pool_without_blocking_empty_email() {
        let mut tracker = CleanupFailureTracker::default();
        tracker.block_email("   ");
        assert!(tracker.blocks_pool_deletion());
        assert!(!tracker.is_email_blocked(""));
        assert!(!tracker.is_email_blocked("sa@example.iam.gserviceaccount.com"));
    }

    #[tokio::test]
    async fn test_cleanup_job_ctx_is_cancelled_without_and_with_control() {
        use super::CleanupJobCtx;
        use crate::job_control::JobControl;
        use std::sync::Arc;

        let ctx_none = CleanupJobCtx {
            job_id: "",
            ctrl: None,
        };
        assert!(!ctx_none.is_cancelled().await);

        let ctrl = Arc::new(JobControl::new());
        let ctx_active = CleanupJobCtx {
            job_id: "job-1",
            ctrl: Some(&ctrl),
        };
        assert!(!ctx_active.is_cancelled().await);

        ctrl.cancel();
        assert!(ctx_active.is_cancelled().await);
    }
}
