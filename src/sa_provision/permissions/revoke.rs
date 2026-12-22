use crate::models::{
    DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRevokeReport,
    SaProvisionRevokeReq, SaRevokeItem,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

impl SaProvisionService {
    /// Preview (`dry_run: true`) or execute (`dry_run: false`) revocation of ONLY the target pool SAs
    /// and/or explicit `group_email` from the selected Shared Drives. Never touches personal Gmail managers.
    pub async fn revoke_sa_drive_permissions(
        &self,
        req: &SaProvisionRevokeReq,
    ) -> Result<SaProvisionRevokeReport> {
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择共享盘管理员账号"))?;
        if !req.dry_run && admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        if req.drive_ids.is_empty() {
            bail!("请至少选择 1 个目标共享盘");
        }

        let (target_emails, target_sa_accounts) = self.resolve_revoke_targets(req).await?;
        if target_emails.is_empty() {
            bail!("未找到任何待收回的 SA 邮箱或群组邮箱");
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

        let mut report = SaProvisionRevokeReport {
            dry_run: req.dry_run,
            ..Default::default()
        };

        for drv in &target_drives {
            self.revoke_permissions_on_drive(
                &admin_acc,
                drv,
                &target_emails,
                req.dry_run,
                &mut report,
            )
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
    ) -> Result<(HashSet<String>, Vec<GoogleAccount>)> {
        let group_email = req.group_email.trim().to_lowercase();
        let pool_id = req.pool_id.trim().to_string();
        let initial_acc_ids = req.account_ids.clone();
        self.db
            .run_blocking(move |db| {
                let mut target_emails: HashSet<String> = HashSet::new();
                let mut target_sa_accounts: Vec<GoogleAccount> = Vec::new();
                if !group_email.is_empty() {
                    target_emails.insert(group_email);
                }

                let mut acc_ids: Vec<String> = initial_acc_ids;
                if !pool_id.is_empty() {
                    if let Some(pool) = db.get_pool(&pool_id)? {
                        for aid in pool.account_ids {
                            if !acc_ids.contains(&aid) {
                                acc_ids.push(aid);
                            }
                        }
                    }
                }
                for aid in &acc_ids {
                    if let Some(acc) = db.get_account(aid.trim())? {
                        // Safety guard: strictly match Service Accounts from pools/ids, never personal Gmail owners
                        if acc.is_service_account() && !acc.email.trim().is_empty() {
                            target_emails.insert(acc.email.trim().to_lowercase());
                            target_sa_accounts.push(acc);
                        }
                    }
                }
                Ok((target_emails, target_sa_accounts))
            })
            .await
    }

    async fn revoke_permissions_on_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        target_emails: &HashSet<String>,
        dry_run: bool,
        report: &mut SaProvisionRevokeReport,
    ) {
        let perms = match self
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
                return;
            }
        };
        let matched = crate::gdrive::match_permissions_for_revoke(&perms, target_emails);
        for p in matched {
            self.revoke_single_permission(admin_acc, drv, p, dry_run, report)
                .await;
        }
    }

    async fn revoke_single_permission(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        perm: DrivePermissionBrief,
        dry_run: bool,
        report: &mut SaProvisionRevokeReport,
    ) {
        report.matched += 1;
        if dry_run {
            report.items.push(SaRevokeItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                permission_id: perm.id,
                perm_type: perm.perm_type,
                email: perm.email_address,
                role: perm.role,
                revoked: false,
                error: String::new(),
            });
            return;
        }

        match self
            .gdrive
            .admin()
            .delete_drive_permission(admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => {
                report.revoked += 1;
                report.items.push(SaRevokeItem {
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
                let emsg = e.to_string();
                report.errors.push(format!(
                    "从「{}」收回 {} 失败: {}",
                    drv.drive_name, perm.email_address, emsg
                ));
                report.items.push(SaRevokeItem {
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
        gentle_throttle_sleep(750, 200, None).await;
    }
}
