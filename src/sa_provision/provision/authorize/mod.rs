mod direct_sa;
mod free_group;
mod group_grant;
mod org_group;

use super::ProvisionJobCtx;
use crate::models::{DriveRecord, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;

impl SaProvisionService {
    pub(super) async fn provision_phase_b_authorize(
        &self,
        req: &SaProvisionRunReq,
        auth_mode: &str,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        match auth_mode {
            "generate_only" => {
                report.steps.push(SaProvisionStepLog {
                    stage: "auth".into(),
                    ok: true,
                    message: format!(
                        "仅建号模式完成：当前共就绪 {} 个 SA 邮箱",
                        report.target_sa_emails.len()
                    ),
                });
                Ok(false)
            }
            "free_group" => {
                self.provision_phase_b_free_group(req, norm_role, target_drives, ctx, report)
                    .await
            }
            "org_group" => {
                self.provision_phase_b_org_group(req, norm_role, target_drives, ctx, report)
                    .await
            }
            "direct_sa" => {
                self.provision_phase_b_direct_sa(req, norm_role, target_drives, ctx, report)
                    .await
            }
            _ => Ok(false),
        }
    }
}
