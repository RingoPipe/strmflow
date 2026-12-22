use super::super::ProvisionJobCtx;
use super::group_grant::GroupDriveGrantSpec;
use crate::models::{
    DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

impl SaProvisionService {
    pub(super) async fn provision_phase_b_org_group(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let ge = req.group_email.trim();
        if ge.is_empty() {
            bail!("域名组织群组模式必须填写目标群组邮箱（例如 sa-pool@your-domain.com）");
        }
        let org_acc = self
            .db
            .get_account(req.org_group_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择域名群组管理员 OAuth 账号"))?;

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
            .await?;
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

        self.sync_org_group_members(&org_acc, ge, ci_res, ctx, report)
            .await;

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
            .db
            .get_account(admin_id)
            .await?
            .ok_or_else(|| anyhow!("共享盘管理员账号不存在"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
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
        org_acc: &GoogleAccount,
        ge: &str,
        ci_res: Option<&str>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) {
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
                .org_add_group_member(org_acc, ge, ci_res, email)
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
                    report
                        .errors
                        .push(format!("拉入组织群组失败 ({}): {}", email, e));
                }
            }
        }
        report.steps.push(SaProvisionStepLog {
            stage: "org_group_members".into(),
            ok: true,
            message: format!(
                "域名群组 {} 成员同步完成：新增 {}，已存在跳过 {}",
                ge, report.group_members_added, report.group_members_skipped
            ),
        });
    }
}
