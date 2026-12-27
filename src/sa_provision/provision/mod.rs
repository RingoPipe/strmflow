mod authorize;
mod context;
mod gcp_setup;
mod role_refresh;
mod targets;

use self::authorize::PhaseBAuthorizeCtx;
pub(crate) use self::context::resolve_provision_auth_mode;
use self::context::{init_provision_report, provision_action_label, ProvisionJobCtx};
use crate::models::{SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::helpers::normalize_drive_perm_role;
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};
use std::time::Instant;

impl SaProvisionService {
    /// Executes the 3-mode Auto SA Provisioner pipeline with gentle anti-abuse throttling,
    /// ActiveJob pause/cancel controls, 600-member Shared Drive safety guard, and automatic post-grant role probe.
    pub async fn run_sa_provision(&self, req: &SaProvisionRunReq) -> Result<SaProvisionRunReport> {
        let t0 = Instant::now();
        let auth_mode = resolve_provision_auth_mode(req)?;
        let norm_role = normalize_drive_perm_role(&req.drive_role);
        if crate::gdrive::is_free_google_group_email(req.group_email.trim()) {
            if let Err(err) = self.record_free_group_history(req.group_email.trim()).await {
                tracing::warn!(
                    group_email = %req.group_email.trim(),
                    error = %crate::sa_provision::helpers::sanitize_error_for_log(&format!("{:#}", err)),
                    "Failed to persist free Google Group history during provisioning"
                );
            }
        }

        if self.has_active_job("sa_provision", "global") {
            bail!("当前已有 SA 自动签发/授权任务正在运行，请等待其完成或先停止后再试");
        }

        let job_guard = self.begin_job(
            "sa_provision",
            "global",
            "全自动 SA 签发器",
            provision_action_label(&auth_mode),
            "初始化任务参数...",
        );
        let job_id = job_guard.id().to_string();
        let ctrl = job_guard.control();
        let ctx = ProvisionJobCtx {
            job_id: &job_id,
            ctrl: &ctrl,
        };

        let mut report = init_provision_report(req, &auth_mode);

        // Phase A: Optional GCP SA Generation
        let (created_ids, phase_a_db_failed) = if req.generate_sas {
            self.provision_phase_a_generate_sas(req, &ctx, &mut report)
                .await?
        } else {
            (Vec::new(), false)
        };

        let abort_after_phase_a = report.cancelled || phase_a_db_failed;

        // Resolve Target SAs & Target Drives for Authorization
        let target_accounts = if abort_after_phase_a {
            Vec::new()
        } else {
            self.resolve_provision_target_sas(req, &created_ids, &mut report)
                .await?
        };
        let target_drives = if abort_after_phase_a {
            Vec::new()
        } else {
            self.resolve_provision_target_drives(req).await?
        };

        // Phase B: 3-Mode Shared Drive Authorization
        let granted_any_drive = if abort_after_phase_a {
            false
        } else {
            let phase_b = PhaseBAuthorizeCtx {
                req,
                norm_role,
                target_drives: &target_drives,
                ctx: &ctx,
            };
            self.provision_phase_b_authorize(&auth_mode, &phase_b, &mut report)
                .await?
        };

        // Phase C: Auto-Refresh Real Drive Role Cache
        if granted_any_drive
            && !abort_after_phase_a
            && !report.cancelled
            && !target_accounts.is_empty()
            && !target_drives.is_empty()
        {
            self.provision_phase_c_refresh_roles(
                &target_drives,
                &target_accounts,
                &ctx,
                &mut report,
            )
            .await?;
        }

        self.finalize_provision_report(t0, &mut report);
        Ok(report)
    }
}
