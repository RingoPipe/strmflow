use super::ProvisionJobCtx;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use uuid::Uuid;

impl SaProvisionService {
    pub(super) async fn resolve_or_create_gcp_project(
        &self,
        req: &SaProvisionRunReq,
        gcp_acc: &GoogleAccount,
        sa_count: usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<String> {
        if !req.create_new_project {
            let pid = req.project_id.trim().to_string();
            if pid.is_empty() {
                bail!("请选择已有 GCP 项目或勾选「新建 GCP 项目」");
            }
            return Ok(pid);
        }

        let raw_name = if req.new_project_name.trim().is_empty() {
            "StrmFlow SA Pool".to_string()
        } else {
            req.new_project_name.trim().to_string()
        };
        let pid = if !req.project_id.trim().is_empty() {
            req.project_id.trim().to_lowercase()
        } else {
            let prefix = crate::gdrive::sanitize_sa_prefix(&raw_name);
            let suffix = &Uuid::new_v4().simple().to_string()[..6];
            let mut cand = format!("{}-{}", prefix, suffix);
            if cand.len() > 30 {
                cand.truncate(30);
                cand = cand.trim_end_matches('-').to_string();
            }
            cand
        };

        self.update_job_progress(
            ctx.job_id,
            format!("正在创建 GCP 项目 {}...", pid),
            0,
            Some(sa_count),
        );
        self.gdrive
            .admin()
            .create_gcp_project(gcp_acc, &pid, &raw_name)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
        report.steps.push(SaProvisionStepLog {
            stage: "gcp_project".into(),
            ok: true,
            message: format!("已创建并激活 GCP 项目 {}", pid),
        });
        Ok(pid)
    }

    pub(super) async fn ensure_gcp_project_apis(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        sa_count: usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) {
        for (svc, label) in [
            ("iam.googleapis.com", "IAM API"),
            ("drive.googleapis.com", "Google Drive API"),
        ] {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!("检查并启用 {}...", label),
                0,
                Some(sa_count),
            );
            let enabled = match self
                .gdrive
                .admin()
                .is_gcp_service_enabled(gcp_acc, project_id, svc)
                .await
            {
                Ok(v) => v,
                Err(err) => {
                    tracing::debug!(
                        project_id = %project_id,
                        service = %svc,
                        error = %sanitize_error_for_log(&err.to_string()),
                        "Checking GCP service state failed; will attempt to enable"
                    );
                    false
                }
            };
            if enabled {
                continue;
            }
            match self
                .gdrive
                .admin()
                .enable_gcp_service(gcp_acc, project_id, svc)
                .await
            {
                Ok(()) => report.steps.push(SaProvisionStepLog {
                    stage: "gcp_api".into(),
                    ok: true,
                    message: format!("已在项目 {} 启用 {}", project_id, label),
                }),
                Err(e) => {
                    let emsg = sanitize_error_for_log(&e.to_string());
                    report.errors.push(format!("启用 {} 失败: {}", label, emsg));
                    report.steps.push(SaProvisionStepLog {
                        stage: "gcp_api".into(),
                        ok: false,
                        message: format!("启用 {} 失败: {}", label, emsg),
                    });
                }
            }
        }
    }
}
