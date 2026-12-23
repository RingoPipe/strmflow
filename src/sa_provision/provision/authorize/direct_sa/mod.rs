mod drive;
mod permission;

use super::super::ProvisionJobCtx;
use crate::models::{DrivePermissionBrief, DriveRecord, SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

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
}
