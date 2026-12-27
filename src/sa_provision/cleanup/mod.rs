mod context;
mod drive_revoke;
mod gcp_iam;
mod local_records;
mod org_group;
mod reporting;
mod targets;

use self::context::{CleanupFailureTracker, CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use self::local_records::LocalCleanupInput;
use self::reporting::init_cleanup_report;
use self::targets::{is_individual_sa_mode, validate_cleanup_req};
use crate::models::{SaCleanupReport, SaCleanupReq};
use crate::sa_provision::{SaProvisionJobGuard, SaProvisionService};
use anyhow::Result;
use std::time::Instant;

impl SaProvisionService {
    /// Unified 4-stage cleanup pipeline with mandatory Dry-Run preview support:
    /// - Revoke Shared Drive permissions (direct SAs and/or group email — works for free `@googlegroups.com` too)
    /// - Remove SAs from Cloud Identity / Workspace org group (and optionally delete the org group itself)
    /// - Delete user-managed Service Accounts in GCP IAM (NEVER deletes GCP projects or default system SAs)
    /// - Delete StrmFlow local SA records and/or the pool itself (safely skipping SAs shared elsewhere)
    pub async fn run_sa_cleanup(&self, req: &SaCleanupReq) -> Result<SaCleanupReport> {
        let t0 = Instant::now();
        validate_cleanup_req(req)?;

        let ge_trimmed = req.group_email.trim().to_string();
        let is_free_group =
            !ge_trimmed.is_empty() && crate::gdrive::is_free_google_group_email(&ge_trimmed);
        if is_free_group && !req.dry_run {
            if let Err(err) = self.record_free_group_history(&ge_trimmed).await {
                tracing::warn!(
                    group_email = %ge_trimmed,
                    error = %crate::sa_provision::helpers::sanitize_error_for_log(&format!("{:#}", err)),
                    "Failed to persist free Google Group history during cleanup"
                );
            }
        }

        let mut report = init_cleanup_report(req, &ge_trimmed, is_free_group);

        let is_individual_sa_mode = is_individual_sa_mode(req);
        let (pool_opt, target_sa_accounts, target_sa_emails_lower) =
            self.resolve_cleanup_targets(req).await?;

        let job_guard = self.begin_cleanup_job(req, pool_opt.as_ref());
        let job_id = job_guard
            .as_ref()
            .map_or_else(String::new, |g| g.id().to_string());
        let ctrl = job_guard.as_ref().map(SaProvisionJobGuard::control);
        let ctx = CleanupJobCtx {
            job_id: &job_id,
            ctrl: ctrl.as_ref(),
        };

        let mut failure_tracker = CleanupFailureTracker::default();
        let targets = CleanupTargets {
            ge_trimmed: &ge_trimmed,
            is_free_group,
            is_individual_sa_mode,
            accounts: &target_sa_accounts,
            emails_lower: &target_sa_emails_lower,
        };
        {
            let mut out = CleanupRunOutput {
                failure_tracker: &mut failure_tracker,
                report: &mut report,
            };

            // Shared Drive permission revocation
            if req.revoke_drive_permissions {
                self.cleanup_stage_1_revoke_drives(req, &targets, &ctx, &mut out)
                    .await?;
            }

            // Org group cleanup
            let effective_delete_org_group = req.delete_org_group && !is_individual_sa_mode;
            if !out.report.cancelled && (req.remove_from_org_group || effective_delete_org_group) {
                self.cleanup_stage_2_org_group(req, &targets, &ctx, &mut out)
                    .await?;
            }

            // GCP cloud SA deletion (keeps GCP project)
            if !out.report.cancelled && req.delete_gcp_sas {
                self.cleanup_stage_3_gcp_sas(req, &target_sa_accounts, &ctx, &mut out)
                    .await?;
            }
        }

        // Local StrmFlow record cleanup
        if !report.cancelled && !req.dry_run && ctx.is_cancelled().await {
            report.cancelled = true;
        }
        if !report.cancelled && (req.delete_local_sas || req.delete_pool) {
            let local_input = LocalCleanupInput {
                req,
                pool_opt: pool_opt.as_ref(),
                is_individual_sa_mode,
                target_sa_accounts: &target_sa_accounts,
                failure_tracker: &failure_tracker,
            };
            self.cleanup_stage_4_local_records(&local_input, &mut report)
                .await?;
        }

        self.finalize_cleanup_report(req.dry_run, t0, &mut report);
        Ok(report)
    }
}
