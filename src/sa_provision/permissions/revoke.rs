use crate::models::{
    DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRevokeReport, SaProvisionRevokeReq,
};
use crate::sa_provision::helpers::{
    build_revoke_item, gentle_throttle_sleep, is_valid_group_email_for_revoke,
    sanitize_error_for_log, select_drives_by_ids,
};
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};
use std::collections::HashSet;

#[derive(Clone, Copy)]
struct DriveRevokeRunCtx<'a> {
    admin_acc: &'a GoogleAccount,
    sa_emails_lower: &'a HashSet<String>,
    group_email_lower: Option<&'a str>,
    dry_run: bool,
}

impl SaProvisionService {
    /// Preview (`dry_run: true`) or execute (`dry_run: false`) revocation of ONLY the target pool SAs
    /// and/or explicit `group_email` from the selected Shared Drives. Never touches personal Gmail managers.
    pub async fn revoke_sa_drive_permissions(
        &self,
        req: &SaProvisionRevokeReq,
    ) -> Result<SaProvisionRevokeReport> {
        let admin_acc = self
            .resolve_drive_admin_account(
                &req.drive_admin_account_id,
                req.dry_run,
                "请选择共享盘管理员账号",
            )
            .await?;
        if !req.drive_ids.iter().any(|id| !id.trim().is_empty()) {
            bail!("请至少选择 1 个目标共享盘");
        }

        let (sa_emails_lower, group_email_lower, target_sa_accounts) =
            self.resolve_revoke_targets(req).await?;
        if sa_emails_lower.is_empty() && group_email_lower.is_none() {
            bail!("未找到任何待收回的 SA 邮箱或群组邮箱");
        }

        let all_drives = self.db.list_drives().await?;
        let target_drives = select_drives_by_ids(&req.drive_ids, &all_drives);

        let mut report = SaProvisionRevokeReport {
            dry_run: req.dry_run,
            ..Default::default()
        };

        let run_ctx = DriveRevokeRunCtx {
            admin_acc: &admin_acc,
            sa_emails_lower: &sa_emails_lower,
            group_email_lower: group_email_lower.as_deref(),
            dry_run: req.dry_run,
        };
        for drv in &target_drives {
            self.revoke_permissions_on_drive(drv, &run_ctx, &mut report)
                .await;
        }

        // Refresh cached drive roles after live revocation
        if !req.dry_run && report.revoked > 0 && !target_sa_accounts.is_empty() {
            self.refresh_sa_drive_role_cache(&target_drives, &target_sa_accounts, None)
                .await?;
        }

        if !req.dry_run {
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "AutoSA",
                format!(
                    "已从共享盘收回 {} 条匹配权限（总匹配 {} 条，错误 {} 条）",
                    report.revoked,
                    report.matched,
                    report.errors.len()
                ),
            );
        }

        Ok(report)
    }

    async fn resolve_revoke_targets(
        &self,
        req: &SaProvisionRevokeReq,
    ) -> Result<(HashSet<String>, Option<String>, Vec<GoogleAccount>)> {
        let (_, target_sa_accounts, sa_emails_lower) = self
            .resolve_pool_and_sa_targets(&req.pool_id, &req.account_ids)
            .await?;
        let is_individual_sa_mode =
            req.pool_id.trim().is_empty() && req.account_ids.iter().any(|id| !id.trim().is_empty());
        let raw_group = req.group_email.trim();
        let group_email_lower = if !raw_group.is_empty() && !is_individual_sa_mode {
            if !is_valid_group_email_for_revoke(raw_group) {
                bail!(
                    "群组邮箱 '{}' 不是有效的群组地址（已禁止将个人 Gmail 作为群组收回）",
                    raw_group
                );
            }
            Some(raw_group.to_lowercase())
        } else {
            None
        };
        Ok((sa_emails_lower, group_email_lower, target_sa_accounts))
    }

    async fn revoke_permissions_on_drive(
        &self,
        drv: &DriveRecord,
        ctx: &DriveRevokeRunCtx<'_>,
        report: &mut SaProvisionRevokeReport,
    ) {
        let matched = match self
            .list_matched_drive_permissions(
                ctx.admin_acc,
                drv,
                ctx.sa_emails_lower,
                ctx.group_email_lower,
            )
            .await
        {
            Ok(p) => p,
            Err(e) => {
                report.errors.push(format!(
                    "获取网盘「{}」成员列表失败: {}",
                    drv.drive_name,
                    sanitize_error_for_log(&e.to_string())
                ));
                return;
            }
        };
        for perm in matched {
            self.revoke_single_permission(drv, perm, ctx, report).await;
        }
    }

    async fn revoke_single_permission(
        &self,
        drv: &DriveRecord,
        perm: DrivePermissionBrief,
        ctx: &DriveRevokeRunCtx<'_>,
        report: &mut SaProvisionRevokeReport,
    ) {
        report.matched += 1;
        if ctx.dry_run {
            report
                .items
                .push(build_revoke_item(drv, perm, false, String::new()));
            return;
        }

        match self
            .gdrive
            .admin()
            .delete_drive_permission(ctx.admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => {
                report.revoked += 1;
                report
                    .items
                    .push(build_revoke_item(drv, perm, true, String::new()));
            }
            Err(e) => {
                let emsg = sanitize_error_for_log(&e.to_string());
                report.errors.push(format!(
                    "从「{}」收回 {} 失败: {}",
                    drv.drive_name, perm.email_address, emsg
                ));
                report.items.push(build_revoke_item(drv, perm, false, emsg));
            }
        }
        gentle_throttle_sleep(750, 200, None).await;
    }
}
