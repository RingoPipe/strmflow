use super::{CleanupFailureTracker, CleanupJobCtx};
use crate::models::{
    DrivePermissionBrief, DriveRecord, GoogleAccount, SaCleanupReport, SaCleanupReq,
    SaProvisionStepLog, SaRevokeItem,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

impl SaProvisionService {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn cleanup_stage_1_revoke_drives(
        &self,
        req: &SaCleanupReq,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        target_sa_emails_lower: &HashSet<String>,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let errors_before = report.errors.len();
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
        let mut drive_targets: HashSet<String> = target_sa_emails_lower.clone();
        // In individual SA cleanup mode (account_ids without pool_id), NEVER kick the entire
        // shared group off Shared Drives — only revoke direct permissions of the selected SAs.
        if !ge_trimmed.is_empty() && !is_individual_sa_mode {
            drive_targets.insert(ge_trimmed.to_lowercase());
        }
        if drive_targets.is_empty() {
            bail!("未找到任何待从共享盘收回的 SA 邮箱或群组邮箱");
        }

        let all_drives = self.db.list_drives().await?;
        let target_drives: Vec<DriveRecord> = req
            .drive_ids
            .iter()
            .filter_map(|did| {
                all_drives
                    .iter()
                    .find(|d| d.drive_id == did.trim())
                    .cloned()
            })
            .collect();

        for (d_idx, drv) in target_drives.iter().enumerate() {
            if ctx.is_cancelled().await {
                report.cancelled = true;
                break;
            }
            ctx.update_progress(
                self,
                format!("阶段 1 · 收回网盘「{}」匹配权限...", drv.drive_name),
                d_idx,
                Some(target_drives.len()),
            );
            self.cleanup_revoke_single_drive(
                &admin_acc,
                drv,
                &drive_targets,
                ge_trimmed,
                is_individual_sa_mode,
                req.dry_run,
                ctx,
                failure_tracker,
                report,
            )
            .await;
        }

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "drive_revoke".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "共享盘权限预览：共匹配 {} 条待收回权限",
                    report.drive_matched
                )
            } else {
                format!(
                    "共享盘权限收回完成：已移除 {} / {} 条权限",
                    report.drive_revoked, report.drive_matched
                )
            },
        });

        // Refresh drive role cache only if we are keeping the local SAs
        if !req.dry_run
            && !report.cancelled
            && report.drive_revoked > 0
            && !req.delete_local_sas
            && !target_sa_accounts.is_empty()
        {
            self.refresh_sa_drive_role_cache(
                &target_drives,
                target_sa_accounts,
                ctx.ctrl.map(|c| c.as_ref()),
            )
            .await?;
            if ctx.ctrl.is_some_and(|c| c.is_cancelled()) {
                report.cancelled = true;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_revoke_single_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        drive_targets: &HashSet<String>,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) {
        let perms = match self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                failure_tracker.block_all_accounts();
                report
                    .errors
                    .push(format!("获取网盘「{}」成员列表失败: {}", drv.drive_name, e));
                return;
            }
        };
        let matched = crate::gdrive::match_permissions_for_revoke(&perms, drive_targets);
        for perm in matched {
            if !self
                .cleanup_revoke_single_permission(
                    admin_acc,
                    drv,
                    perm,
                    ge_trimmed,
                    is_individual_sa_mode,
                    dry_run,
                    ctx,
                    failure_tracker,
                    report,
                )
                .await
            {
                break;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_revoke_single_permission(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        perm: DrivePermissionBrief,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> bool {
        report.drive_matched += 1;
        if dry_run {
            report.drive_items.push(SaRevokeItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                permission_id: perm.id,
                perm_type: perm.perm_type,
                email: perm.email_address,
                role: perm.role,
                revoked: false,
                error: String::new(),
            });
            return true;
        }
        if ctx.is_cancelled().await {
            report.cancelled = true;
            return false;
        }
        match self
            .gdrive
            .admin()
            .delete_drive_permission(admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => {
                report.drive_revoked += 1;
                report.drive_items.push(SaRevokeItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    permission_id: perm.id,
                    perm_type: perm.perm_type,
                    email: perm.email_address,
                    role: perm.role,
                    revoked: true,
                    error: String::new(),
                });
            }
            Err(e) => {
                let is_shared_group = !ge_trimmed.is_empty()
                    && !is_individual_sa_mode
                    && (perm.perm_type.eq_ignore_ascii_case("group")
                        || perm.email_address.trim().eq_ignore_ascii_case(ge_trimmed));
                if is_shared_group {
                    failure_tracker.block_all_accounts();
                } else {
                    failure_tracker.block_email(&perm.email_address);
                }
                let emsg = e.to_string();
                report.errors.push(format!(
                    "从「{}」收回 {} 失败: {}",
                    drv.drive_name, perm.email_address, emsg
                ));
                report.drive_items.push(SaRevokeItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    permission_id: perm.id,
                    perm_type: perm.perm_type,
                    email: perm.email_address,
                    role: perm.role,
                    revoked: false,
                    error: emsg,
                });
            }
        }
        if gentle_throttle_sleep(450, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
            report.cancelled = true;
            return false;
        }
        true
    }
}
