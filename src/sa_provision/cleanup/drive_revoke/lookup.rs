use super::super::{CleanupRunOutput, CleanupTargets};
use super::report::record_drive_list_error;
use crate::models::{DrivePermissionBrief, DriveRecord, GoogleAccount, SaCleanupReq};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

pub(super) struct DriveRevokePlan {
    pub(super) admin_acc: GoogleAccount,
    pub(super) drive_targets: HashSet<String>,
    pub(super) target_drives: Vec<DriveRecord>,
}

pub(super) fn build_drive_revoke_targets(targets: &CleanupTargets<'_>) -> Result<HashSet<String>> {
    let mut drive_targets: HashSet<String> = targets.emails_lower.clone();
    // In individual SA cleanup mode (account_ids without pool_id), NEVER kick the entire
    // shared group off Shared Drives — only revoke direct permissions of the selected SAs.
    if !targets.ge_trimmed.is_empty() && !targets.is_individual_sa_mode {
        drive_targets.insert(targets.ge_trimmed.to_lowercase());
    }
    if drive_targets.is_empty() {
        bail!("未找到任何待从共享盘收回的 SA 邮箱或群组邮箱");
    }
    Ok(drive_targets)
}

pub(super) fn select_target_drives(
    drive_ids: &[String],
    all_drives: &[DriveRecord],
) -> Vec<DriveRecord> {
    drive_ids
        .iter()
        .filter_map(|did| {
            all_drives
                .iter()
                .find(|d| d.drive_id == did.trim())
                .cloned()
        })
        .collect()
}

impl SaProvisionService {
    pub(super) async fn resolve_drive_revoke_plan(
        &self,
        req: &SaCleanupReq,
        targets: &CleanupTargets<'_>,
    ) -> Result<DriveRevokePlan> {
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 1（共享盘收回）请选择共享盘管理员账号"))?;
        if !req.dry_run && admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        if req.drive_ids.is_empty() {
            bail!("阶段 1（共享盘收回）请至少勾选 1 个目标共享盘");
        }
        let drive_targets = build_drive_revoke_targets(targets)?;
        let all_drives = self.db.list_drives().await?;
        let target_drives = select_target_drives(&req.drive_ids, &all_drives);
        Ok(DriveRevokePlan {
            admin_acc,
            drive_targets,
            target_drives,
        })
    }

    pub(super) async fn fetch_matched_drive_permissions(
        &self,
        drv: &DriveRecord,
        drive_targets: &HashSet<String>,
        admin_acc: &GoogleAccount,
        out: &mut CleanupRunOutput<'_>,
    ) -> Option<Vec<DrivePermissionBrief>> {
        let perms = match self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                record_drive_list_error(drv, &e, out);
                return None;
            }
        };
        Some(crate::gdrive::match_permissions_for_revoke(
            &perms,
            drive_targets,
        ))
    }
}
