use super::super::ProvisionJobCtx;
use super::group_grant::GroupDriveGrantSpec;
use super::PhaseBAuthorizeCtx;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

struct OrgGroupSyncTarget<'a> {
    org_acc: &'a GoogleAccount,
    group_email: &'a str,
    cloud_identity_res: Option<&'a str>,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_b_org_group(
        &self,
        phase: &PhaseBAuthorizeCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let PhaseBAuthorizeCtx {
            req,
            norm_role,
            target_drives,
            ctx,
        } = *phase;
        let ge = req.group_email.trim();
        if ge.is_empty() {
            bail!("域名组织群组模式必须填写目标群组邮箱（例如 sa-pool@your-domain.com）");
        }
        let org_acc = self
            .resolve_oauth_admin_account(
                &req.org_group_account_id,
                false,
                "请选择域名群组管理员 OAuth 账号",
                "域名群组管理员账号必须是人类 OAuth 账号",
            )
            .await?;

        if ctx.ctrl.wait_if_paused_or_cancelled().await {
            report.cancelled = true;
            return Ok(false);
        }

        self.update_job_progress(
            ctx.job_id,
            format!("检查/创建域名组织群组 {}...", ge),
            0,
            Some(report.target_sa_emails.len()),
        );
        let group_handle = self
            .gdrive
            .admin()
            .org_ensure_group(&org_acc, ge, &req.group_name, req.create_group_if_missing)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
        let ci_res = if group_handle.starts_with("groups/") {
            Some(group_handle.as_str())
        } else {
            None
        };
        report.steps.push(SaProvisionStepLog {
            stage: "org_group".into(),
            ok: true,
            message: format!("域名群组 {} 已就绪 ({})", ge, group_handle),
        });

        let sync_target = OrgGroupSyncTarget {
            org_acc: &org_acc,
            group_email: ge,
            cloud_identity_res: ci_res,
        };
        self.sync_org_group_members(&sync_target, ctx, report).await;

        if report.cancelled {
            return Ok(false);
        }
        let admin_id = req.drive_admin_account_id.trim();
        if admin_id.is_empty() {
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant_manual".into(),
                ok: true,
                message: format!(
                    "未填写共享盘管理员账号：SA 已全部自动加入群组 {}，请稍后手动将该群组添加到目标共享盘",
                    ge
                ),
            });
            return Ok(false);
        }
        if target_drives.is_empty() {
            return Ok(false);
        }

        let admin_acc = self
            .resolve_drive_admin_account(admin_id, false, "共享盘管理员账号不存在")
            .await?;
        self.grant_group_to_drives(
            &admin_acc,
            target_drives,
            GroupDriveGrantSpec {
                group_email: ge,
                norm_role,
                group_kind_label: "域名群组",
                progress_prefix: "正在将域名群组",
                progress_verb: "授权到网盘",
            },
            ctx,
            report,
        )
        .await
    }

    async fn sync_org_group_members(
        &self,
        target: &OrgGroupSyncTarget<'_>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) {
        let errors_before = report.errors.len();
        let emails = report.target_sa_emails.clone();
        for (idx, email) in emails.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!("拉 SA 入组织群组 ({}/{})：{}", idx + 1, emails.len(), email),
                idx,
                Some(emails.len()),
            );
            match self
                .gdrive
                .admin()
                .org_add_group_member(
                    target.org_acc,
                    target.group_email,
                    target.cloud_identity_res,
                    email,
                )
                .await
            {
                Ok(true) => {
                    report.group_members_added += 1;
                    if gentle_throttle_sleep(550, 200, Some(ctx.ctrl)).await {
                        report.cancelled = true;
                        break;
                    }
                }
                Ok(false) => {
                    report.group_members_skipped += 1;
                }
                Err(e) => {
                    report.errors.push(format!(
                        "拉入组织群组失败 ({}): {}",
                        email,
                        sanitize_error_for_log(&e.to_string())
                    ));
                }
            }
        }
        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "org_group_members".into(),
            ok: stage_ok,
            message: format!(
                "域名群组 {} 成员同步完成：新增 {}，已存在跳过 {}",
                target.group_email, report.group_members_added, report.group_members_skipped
            ),
        });
    }
}
