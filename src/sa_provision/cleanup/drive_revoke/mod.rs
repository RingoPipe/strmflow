mod execute;
mod lookup;
mod report;

use self::report::record_drive_revoke_stage_step;
use super::{CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use crate::models::{GoogleAccount, SaCleanupReq};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(super) struct DriveRevokeCtx<'a> {
    pub(super) admin_acc: &'a GoogleAccount,
    pub(super) sa_emails_lower: &'a HashSet<String>,
    pub(super) group_email_lower: Option<&'a str>,
    pub(super) ge_trimmed: &'a str,
    pub(super) is_individual_sa_mode: bool,
    pub(super) dry_run: bool,
}

impl SaProvisionService {
    pub(super) async fn cleanup_stage_1_revoke_drives(
        &self,
        req: &SaCleanupReq,
        targets: &CleanupTargets<'_>,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> Result<()> {
        let errors_before = out.report.errors.len();
        let plan = self.resolve_drive_revoke_plan(req, targets).await?;

        let rev_ctx = DriveRevokeCtx {
            admin_acc: &plan.admin_acc,
            sa_emails_lower: &plan.sa_emails_lower,
            group_email_lower: plan.group_email_lower.as_deref(),
            ge_trimmed: targets.ge_trimmed,
            is_individual_sa_mode: targets.is_individual_sa_mode,
            dry_run: req.dry_run,
        };
        for (d_idx, drv) in plan.target_drives.iter().enumerate() {
            if ctx.is_cancelled().await {
                out.report.cancelled = true;
                break;
            }
            ctx.update_progress(
                self,
                format!("阶段 1 · 收回网盘「{}」匹配权限...", drv.drive_name),
                d_idx,
                Some(plan.target_drives.len()),
            );
            self.cleanup_revoke_single_drive(drv, &rev_ctx, ctx, out)
                .await;
        }

        record_drive_revoke_stage_step(req.dry_run, errors_before, out.report);

        // Refresh drive role cache only if we are keeping the local SAs
        if !req.dry_run
            && !out.report.cancelled
            && out.report.drive_revoked > 0
            && !req.delete_local_sas
            && !targets.accounts.is_empty()
        {
            self.refresh_sa_drive_role_cache(
                &plan.target_drives,
                targets.accounts,
                ctx.ctrl.map(|c| c.as_ref()),
            )
            .await?;
            if ctx.ctrl.is_some_and(|c| c.is_cancelled()) {
                out.report.cancelled = true;
            }
        }
        Ok(())
    }
}
