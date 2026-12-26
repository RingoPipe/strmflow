mod mutations;
mod queries;
mod summary;

use self::queries::{plan_local_sa_deletions, plan_pool_deletion, LocalSaCleanupOutcome};
use self::summary::{record_local_cleanup_stage_step, LocalCleanupSummary};
use super::CleanupFailureTracker;
use crate::models::{AccountPool, GoogleAccount, SaCleanupReport, SaCleanupReq};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;

pub(super) struct LocalCleanupInput<'a> {
    pub(super) req: &'a SaCleanupReq,
    pub(super) pool_opt: Option<&'a AccountPool>,
    pub(super) is_individual_sa_mode: bool,
    pub(super) target_sa_accounts: &'a [GoogleAccount],
    pub(super) failure_tracker: &'a CleanupFailureTracker,
}

impl SaProvisionService {
    pub(super) async fn cleanup_stage_4_local_records(
        &self,
        input: &LocalCleanupInput<'_>,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let snapshot = self.load_local_cleanup_snapshot().await?;
        let target_pid = input.req.pool_id.trim();

        let sa_outcome = if input.req.delete_local_sas {
            let mut plan = plan_local_sa_deletions(
                target_pid,
                input.is_individual_sa_mode,
                input.target_sa_accounts,
                &snapshot,
                input.failure_tracker,
            );
            report.local_sas_matched += plan.targets.len();
            let delete_failed = self
                .execute_local_sa_deletions(
                    input.req.dry_run,
                    &plan.targets,
                    &mut plan.items,
                    report,
                )
                .await;
            report.local_sas.extend(plan.items);
            LocalSaCleanupOutcome {
                retained_blocked: plan.retained_blocked,
                delete_failed,
            }
        } else {
            LocalSaCleanupOutcome {
                retained_blocked: 0,
                delete_failed: false,
            }
        };

        let pool_plan = plan_pool_deletion(input, &snapshot, &sa_outcome);
        if pool_plan.will_delete {
            report.pool_will_delete = true;
            report.unbound_drives = pool_plan.unbound_drives;
        }

        let pool_delete_failed = if !input.req.dry_run && report.pool_will_delete {
            self.delete_local_pool(target_pid, report).await
        } else {
            false
        };

        let summary = LocalCleanupSummary {
            retained_blocked: sa_outcome.retained_blocked,
            local_delete_failed: sa_outcome.delete_failed,
            pool_skipped_due_to_upstream: pool_plan.skipped_due_to_upstream,
            pool_skipped_due_to_local_error: pool_plan.skipped_due_to_local_error,
            pool_delete_failed,
        };
        record_local_cleanup_stage_step(input.req.dry_run, &summary, report);
        Ok(())
    }
}
