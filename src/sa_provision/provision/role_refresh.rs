use super::ProvisionJobCtx;
use crate::models::{DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::gentle_throttle_sleep_duration;
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::time::Duration;

impl SaProvisionService {
    pub(super) async fn provision_phase_c_refresh_roles(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        if ctx.ctrl.wait_if_paused_or_cancelled().await {
            report.cancelled = true;
            return Ok(());
        }
        let total_probes = target_accounts.len().saturating_mul(target_drives.len());
        self.update_job_progress(
            ctx.job_id,
            "等待权限生效并自动复检共享盘真实角色...",
            0,
            Some(total_probes),
        );
        if gentle_throttle_sleep_duration(Duration::from_millis(1500), Some(ctx.ctrl)).await {
            report.cancelled = true;
            return Ok(());
        }
        self.refresh_sa_drive_role_cache(target_drives, target_accounts, Some(ctx.ctrl))
            .await?;
        if ctx.ctrl.is_cancelled() {
            report.cancelled = true;
            return Ok(());
        }
        report.steps.push(SaProvisionStepLog {
            stage: "role_probe".into(),
            ok: true,
            message: format!(
                "已自动刷新 {} 个 SA × {} 个网盘的真实云端角色缓存",
                target_accounts.len(),
                target_drives.len()
            ),
        });
        Ok(())
    }
}
