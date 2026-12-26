mod drive;
mod permission;

use super::super::ProvisionJobCtx;
use super::PhaseBAuthorizeCtx;
use crate::models::{DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRunReport};
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};

struct DirectSaDriveCtx<'a> {
    admin_acc: &'a GoogleAccount,
    norm_role: &'a str,
    ctx: &'a ProvisionJobCtx<'a>,
}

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
        phase: &PhaseBAuthorizeCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let PhaseBAuthorizeCtx {
            req,
            norm_role,
            target_drives,
            ctx,
        } = *phase;
        if target_drives.is_empty() {
            bail!("管理员直加 SA 模式请至少勾选 1 个目标共享盘");
        }
        if report.target_sa_emails.is_empty() {
            bail!("没有可供授权的 Service Account 邮箱");
        }
        let admin_acc = self
            .resolve_drive_admin_account(
                &req.drive_admin_account_id,
                false,
                "请选择共享盘管理员 OAuth 账号",
            )
            .await?;

        let direct_ctx = DirectSaDriveCtx {
            admin_acc: &admin_acc,
            norm_role,
            ctx,
        };
        let mut progress = DirectSaDriveProgress {
            total_ops: target_drives
                .len()
                .saturating_mul(report.target_sa_emails.len()),
            done_ops: 0,
        };
        let mut granted_any = false;

        for drv in target_drives {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            if self
                .provision_direct_sa_on_drive(drv, &direct_ctx, &mut progress, report)
                .await
            {
                granted_any = true;
            }
            if report.cancelled {
                break;
            }
        }
        Ok(granted_any)
    }
}
