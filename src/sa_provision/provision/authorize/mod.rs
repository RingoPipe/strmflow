mod direct_sa;
mod free_group;
mod group_grant;
mod org_group;

use super::ProvisionJobCtx;
use crate::models::{DriveRecord, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;

#[derive(Clone, Copy)]
pub(super) struct PhaseBAuthorizeCtx<'a> {
    pub(super) req: &'a SaProvisionRunReq,
    pub(super) norm_role: &'a str,
    pub(super) target_drives: &'a [DriveRecord],
    pub(super) ctx: &'a ProvisionJobCtx<'a>,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_b_authorize(
        &self,
        auth_mode: &str,
        phase: &PhaseBAuthorizeCtx<'_>,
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
            "free_group" => self.provision_phase_b_free_group(phase, report).await,
            "org_group" => self.provision_phase_b_org_group(phase, report).await,
            "direct_sa" => self.provision_phase_b_direct_sa(phase, report).await,
            _ => Ok(false),
        }
    }
}
