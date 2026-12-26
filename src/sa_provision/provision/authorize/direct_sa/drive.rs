use super::{DirectSaDriveCtx, DirectSaDriveProgress, DirectSaPermTarget, DriveDirectSaCounters};
use crate::models::{DrivePermissionBrief, DriveRecord, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use std::collections::HashMap;

impl SaProvisionService {
    pub(super) async fn provision_direct_sa_on_drive(
        &self,
        drv: &DriveRecord,
        direct_ctx: &DirectSaDriveCtx<'_>,
        progress: &mut DirectSaDriveProgress,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let Some(existing_perms) = self
            .preflight_direct_sa_drive(drv, direct_ctx, progress, report)
            .await
        else {
            return false;
        };

        let existing_by_email: HashMap<String, &DrivePermissionBrief> = existing_perms
            .iter()
            .map(|p| (p.email_address.trim().to_lowercase(), p))
            .collect();

        let total_ops = progress.total_ops;
        let done_ops = &mut progress.done_ops;
        let mut counters = DriveDirectSaCounters::default();
        let mut granted_any = false;
        let errors_before = report.errors.len();
        let emails = report.target_sa_emails.clone();

        for email in &emails {
            if direct_ctx.ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            *done_ops += 1;
            self.update_job_progress(
                direct_ctx.ctx.job_id,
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
                    direct_ctx.admin_acc,
                    DirectSaPermTarget {
                        drv,
                        email,
                        norm_role: direct_ctx.norm_role,
                        existing,
                    },
                    Some(direct_ctx.ctx.ctrl),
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

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "direct_sa".into(),
            ok: stage_ok,
            message: format!(
                "网盘「{}」直加完成：新增 {}，更新 {}，已存在跳过 {}",
                drv.drive_name, counters.created, counters.updated, counters.skipped
            ),
        });
        granted_any
    }

    async fn preflight_direct_sa_drive(
        &self,
        drv: &DriveRecord,
        direct_ctx: &DirectSaDriveCtx<'_>,
        progress: &mut DirectSaDriveProgress,
        report: &mut SaProvisionRunReport,
    ) -> Option<Vec<DrivePermissionBrief>> {
        self.update_job_progress(
            direct_ctx.ctx.job_id,
            format!("校验网盘「{}」管理员权限与 600 成员水位...", drv.drive_name),
            progress.done_ops,
            Some(progress.total_ops),
        );

        let target_count = report.target_sa_emails.len();
        match self
            .gdrive
            .admin()
            .get_drive_admin_meta(direct_ctx.admin_acc, &drv.drive_id)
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
                progress.done_ops += target_count;
                return None;
            }
            Err(e) => {
                report.errors.push(format!(
                    "检查网盘「{}」管理权限失败: {}",
                    drv.drive_name,
                    sanitize_error_for_log(&e.to_string())
                ));
                progress.done_ops += target_count;
                return None;
            }
        }

        let existing_perms = match self
            .gdrive
            .admin()
            .list_drive_permissions(direct_ctx.admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                report.errors.push(format!(
                    "获取网盘「{}」成员列表失败: {}",
                    drv.drive_name,
                    sanitize_error_for_log(&e.to_string())
                ));
                progress.done_ops += target_count;
                return None;
            }
        };

        let existing_emails: std::collections::HashSet<String> = existing_perms
            .iter()
            .map(|p| p.email_address.trim().to_lowercase())
            .collect();
        let new_unique = report
            .target_sa_emails
            .iter()
            .filter(|em| !existing_emails.contains(&em.to_lowercase()))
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
            progress.done_ops += target_count;
            return None;
        }
        Some(existing_perms)
    }
}
