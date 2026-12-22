use super::super::ProvisionJobCtx;
use crate::models::{
    DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionRunReq,
    SaProvisionStepLog,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;

struct DirectSaDriveProgress {
    total_ops: usize,
    done_ops: usize,
}

struct DirectSaPermTarget<'a> {
    drv: &'a DriveRecord,
    email: &'a str,
    norm_role: &'a str,
    existing: Option<&'a DrivePermissionBrief>,
}

#[derive(Default)]
struct DriveDirectSaCounters {
    created: usize,
    updated: usize,
    skipped: usize,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_b_direct_sa(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        if target_drives.is_empty() {
            bail!("管理员直加 SA 模式请至少勾选 1 个目标共享盘");
        }
        if report.target_sa_emails.is_empty() {
            bail!("没有可供授权的 Service Account 邮箱");
        }
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择共享盘管理员 OAuth 账号"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }

        let mut progress = DirectSaDriveProgress {
            total_ops: target_drives.len() * report.target_sa_emails.len(),
            done_ops: 0,
        };
        let mut granted_any = false;

        for drv in target_drives {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            if self
                .provision_direct_sa_on_drive(
                    &admin_acc,
                    drv,
                    norm_role,
                    &mut progress,
                    ctx,
                    report,
                )
                .await
            {
                granted_any = true;
            }
        }
        Ok(granted_any)
    }

    async fn provision_direct_sa_on_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        norm_role: &str,
        progress: &mut DirectSaDriveProgress,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let total_ops = progress.total_ops;
        let done_ops = &mut progress.done_ops;
        self.update_job_progress(
            ctx.job_id,
            format!("校验网盘「{}」管理员权限与 600 成员水位...", drv.drive_name),
            *done_ops,
            Some(total_ops),
        );

        let target_count = report.target_sa_emails.len();
        match self
            .gdrive
            .admin()
            .get_drive_admin_meta(admin_acc, &drv.drive_id)
            .await
        {
            Ok((true, _)) => {}
            Ok((false, _)) => {
                let msg = format!(
                    "跳过网盘「{}」：当前账号不是该共享盘管理员（canManageMembers=false）",
                    drv.drive_name
                );
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "drive_check".into(),
                    ok: false,
                    message: msg,
                });
                *done_ops += target_count;
                return false;
            }
            Err(e) => {
                report
                    .errors
                    .push(format!("检查网盘「{}」管理权限失败: {}", drv.drive_name, e));
                *done_ops += target_count;
                return false;
            }
        }

        let existing_perms = match self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                report
                    .errors
                    .push(format!("获取网盘「{}」成员列表失败: {}", drv.drive_name, e));
                *done_ops += target_count;
                return false;
            }
        };

        let existing_by_email: HashMap<String, &DrivePermissionBrief> = existing_perms
            .iter()
            .map(|p| (p.email_address.trim().to_lowercase(), p))
            .collect();

        let new_unique = report
            .target_sa_emails
            .iter()
            .filter(|em| !existing_by_email.contains_key(&em.to_lowercase()))
            .count();
        if let Err(e) =
            crate::gdrive::check_drive_member_headroom(existing_perms.len(), new_unique, 595)
        {
            let msg = format!("网盘「{}」：{}", drv.drive_name, e);
            report.errors.push(msg.clone());
            report.steps.push(SaProvisionStepLog {
                stage: "headroom".into(),
                ok: false,
                message: msg,
            });
            *done_ops += target_count;
            return false;
        }

        let mut counters = DriveDirectSaCounters::default();
        let mut granted_any = false;
        let emails = report.target_sa_emails.clone();

        for email in &emails {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            *done_ops += 1;
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "直加 SA 到「{}」({}/{})：{}",
                    drv.drive_name, *done_ops, total_ops, email
                ),
                *done_ops,
                Some(total_ops),
            );
            let existing = existing_by_email.get(&email.to_lowercase()).copied();
            if self
                .apply_direct_sa_permission(
                    admin_acc,
                    DirectSaPermTarget {
                        drv,
                        email,
                        norm_role,
                        existing,
                    },
                    Some(ctx.ctrl),
                    &mut counters,
                    report,
                )
                .await
            {
                granted_any = true;
            }
            if report.cancelled {
                break;
            }
        }

        report.steps.push(SaProvisionStepLog {
            stage: "direct_sa".into(),
            ok: true,
            message: format!(
                "网盘「{}」直加完成：新增 {}，更新 {}，已存在跳过 {}",
                drv.drive_name, counters.created, counters.updated, counters.skipped
            ),
        });
        granted_any
    }

    async fn apply_direct_sa_permission(
        &self,
        admin_acc: &GoogleAccount,
        target: DirectSaPermTarget<'_>,
        control: Option<&crate::job_control::JobControl>,
        counters: &mut DriveDirectSaCounters,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let DirectSaPermTarget {
            drv,
            email,
            norm_role,
            existing,
        } = target;
        if let Some(ex) = existing {
            if ex.role.eq_ignore_ascii_case(norm_role) {
                counters.skipped += 1;
                report.drive_perms_skipped += 1;
                return false;
            }
            let ok = match self
                .gdrive
                .admin()
                .update_drive_permission(admin_acc, &drv.drive_id, &ex.id, norm_role)
                .await
            {
                Ok(()) => {
                    counters.updated += 1;
                    report.drive_perms_updated += 1;
                    true
                }
                Err(e) => {
                    report.errors.push(format!(
                        "更新 {} 在「{}」的角色失败: {}",
                        email, drv.drive_name, e
                    ));
                    false
                }
            };
            if gentle_throttle_sleep(950, 250, control).await {
                report.cancelled = true;
            }
            return ok;
        }

        let ok = match self
            .gdrive
            .admin()
            .create_drive_permission(admin_acc, &drv.drive_id, "user", email, norm_role)
            .await
        {
            Ok(()) => {
                counters.created += 1;
                report.drive_perms_created += 1;
                true
            }
            Err(e) => {
                report.errors.push(format!(
                    "直加 {} 到「{}」失败: {}",
                    email, drv.drive_name, e
                ));
                false
            }
        };
        if gentle_throttle_sleep(1050, 300, control).await {
            report.cancelled = true;
        }
        ok
    }
}
