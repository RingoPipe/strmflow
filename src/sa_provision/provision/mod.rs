mod authorize;
mod gcp_setup;

use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::{
    DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::normalize_drive_perm_role;
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub(crate) fn resolve_provision_auth_mode(req: &SaProvisionRunReq) -> Result<String> {
    match req.auth_mode.trim().to_ascii_lowercase().as_str() {
        "generate_only" | "org_group" | "free_group" | "direct_sa" => {
            Ok(req.auth_mode.trim().to_ascii_lowercase())
        }
        "" => {
            if !req.drive_ids.is_empty() {
                Ok("direct_sa".to_string())
            } else {
                Ok("generate_only".to_string())
            }
        }
        other => bail!("不支持的授权模式: {}", other),
    }
}

struct ProvisionJobCtx<'a> {
    job_id: &'a str,
    ctrl: &'a JobControl,
}

impl SaProvisionService {
    /// Executes the 3-mode Auto SA Provisioner pipeline with gentle anti-abuse throttling,
    /// ActiveJob pause/cancel controls, 600-member Shared Drive safety guard, and automatic post-grant role probe.
    pub async fn run_sa_provision(&self, req: &SaProvisionRunReq) -> Result<SaProvisionRunReport> {
        let t0 = Instant::now();
        let auth_mode = resolve_provision_auth_mode(req)?;
        let norm_role = normalize_drive_perm_role(&req.drive_role);
        if GoogleDriveHub::is_free_google_group_email(req.group_email.trim()) {
            let _ = self.record_free_group_history(req.group_email.trim()).await;
        }

        if self.has_active_job("sa_provision", "global") {
            bail!("当前已有 SA 自动签发/授权任务正在运行，请等待其完成或先停止后再试");
        }

        let action_label = match auth_mode.as_str() {
            "org_group" => "SA 签发 + 域名群组全自动授权",
            "free_group" => "SA 签发 + 免费群组授权",
            "direct_sa" => "SA 签发 + 共享盘直加授权",
            _ => "GCP SA 自动批量签发",
        };
        let job_guard = self.begin_job(
            "sa_provision",
            "global",
            "全自动 SA 签发器",
            action_label,
            "初始化任务参数...",
        );
        let job_id = job_guard.id().to_string();
        let ctrl = job_guard.control();
        let ctx = ProvisionJobCtx {
            job_id: &job_id,
            ctrl: &ctrl,
        };

        let mut report = SaProvisionRunReport {
            project_id: req.project_id.trim().to_string(),
            pool_id: req.pool_id.trim().to_string(),
            auth_mode: auth_mode.clone(),
            group_email: req.group_email.trim().to_string(),
            ..Default::default()
        };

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
        let target_drives: Vec<DriveRecord> = if abort_after_phase_a {
            Vec::new()
        } else {
            let all_drives = self.db.list_drives().await?;
            req.drive_ids
                .iter()
                .filter_map(|did| {
                    all_drives
                        .iter()
                        .find(|d| d.drive_id == did.trim())
                        .cloned()
                })
                .collect()
        };

        // Phase B: 3-Mode Shared Drive Authorization
        let granted_any_drive = if abort_after_phase_a {
            false
        } else {
            self.provision_phase_b_authorize(
                req,
                &auth_mode,
                norm_role,
                &target_drives,
                &ctx,
                &mut report,
            )
            .await?
        };

        // Phase C: Auto-Refresh Real Drive Role Cache
        if granted_any_drive
            && !abort_after_phase_a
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

        report.duration_ms = t0.elapsed().as_millis();
        self.emit_log(
            if report.errors.is_empty() {
                "SUCCESS"
            } else {
                "WARN"
            },
            "AutoSA",
            format!(
                "全自动 SA 任务结束 ({})：新签发 {} SA，群组 +{}，网盘授权 +{} / 更新 {} / 跳过 {}，错误 {} 条，耗时 {:.1}s",
                report.auth_mode,
                report.created_sa_count,
                report.group_members_added,
                report.drive_perms_created,
                report.drive_perms_updated,
                report.drive_perms_skipped,
                report.errors.len(),
                report.duration_ms as f64 / 1000.0
            ),
        );
        Ok(report)
    }

    async fn resolve_provision_target_sas(
        &self,
        req: &SaProvisionRunReq,
        created_ids: &[String],
        report: &mut SaProvisionRunReport,
    ) -> Result<Vec<GoogleAccount>> {
        let mut target_account_ids: Vec<String> = Vec::new();
        if !created_ids.is_empty() {
            target_account_ids.extend(created_ids.iter().cloned());
        } else {
            if !req.pool_id.trim().is_empty() {
                if let Some(pool) = self.db.get_pool(req.pool_id.trim()).await? {
                    report.pool_id = pool.id.clone();
                    target_account_ids.extend(pool.account_ids);
                }
            }
            for aid in &req.account_ids {
                let t = aid.trim();
                if !t.is_empty() && !target_account_ids.iter().any(|x| x == t) {
                    target_account_ids.push(t.to_string());
                }
            }
        }

        let (target_accounts, target_emails) = self
            .db
            .run_blocking(move |db| {
                let mut target_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_emails: Vec<String> = Vec::new();
                let mut seen_emails = HashSet::new();
                for aid in &target_account_ids {
                    let Some(acc) = db.get_account(aid)? else {
                        continue;
                    };
                    if !acc.is_service_account() || acc.email.trim().is_empty() {
                        continue;
                    }
                    let low = acc.email.trim().to_lowercase();
                    if seen_emails.insert(low) {
                        target_emails.push(acc.email.trim().to_string());
                        target_accounts.push(acc);
                    }
                }
                Ok((target_accounts, target_emails))
            })
            .await?;
        report.target_sa_emails.extend(target_emails);
        Ok(target_accounts)
    }

    async fn provision_phase_c_refresh_roles(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        self.update_job_progress(
            ctx.job_id,
            "等待权限生效并自动复检共享盘真实角色...",
            0,
            Some(target_accounts.len() * target_drives.len()),
        );
        tokio::time::sleep(Duration::from_millis(1500)).await;
        self.refresh_sa_drive_role_cache(target_drives, target_accounts, Some(ctx.ctrl))
            .await?;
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
