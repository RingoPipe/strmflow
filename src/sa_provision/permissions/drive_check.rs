use crate::models::{DriveAdminCheckItem, DriveRecord, GoogleAccount};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, Result};
use std::collections::HashSet;

impl SaProvisionService {
    /// Pre-checks Shared Drives with `admin_account_id`: verifies `canManageMembers`, `domainUsersOnly`,
    /// current member count (vs Google 600 cap), group count, direct SA count, and overlap with `candidate_emails`.
    pub async fn check_drives_for_sa_provision(
        &self,
        admin_account_id: &str,
        drive_ids: &[String],
        candidate_emails: &[String],
    ) -> Result<Vec<DriveAdminCheckItem>> {
        let admin_id_owned = admin_account_id.trim().to_string();
        let (acc, all_drives) = self
            .db
            .run_blocking(move |db| {
                let acc = db
                    .get_account(&admin_id_owned)?
                    .ok_or_else(|| anyhow!("共享盘管理员账号不存在"))?;
                let all_drives = db.list_drives()?;
                Ok((acc, all_drives))
            })
            .await?;
        let targets: Vec<DriveRecord> = if drive_ids.is_empty() {
            all_drives
                .into_iter()
                .filter(|d| d.is_team_drive && d.drive_id != "root")
                .collect()
        } else {
            let wanted: HashSet<&str> = drive_ids
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .collect();
            all_drives
                .into_iter()
                .filter(|d| wanted.contains(d.drive_id.as_str()))
                .collect()
        };

        let cand_lower: HashSet<String> = candidate_emails
            .iter()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();

        let mut results = Vec::with_capacity(targets.len());
        for drv in targets {
            let item = self
                .check_single_drive_for_sa_provision(&acc, &drv, &cand_lower)
                .await;
            results.push(item);
        }
        Ok(results)
    }

    async fn check_single_drive_for_sa_provision(
        &self,
        acc: &GoogleAccount,
        drv: &DriveRecord,
        cand_lower: &HashSet<String>,
    ) -> DriveAdminCheckItem {
        let mut item = DriveAdminCheckItem {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            can_manage_members: false,
            domain_users_only: false,
            total_members: 0,
            group_members: 0,
            direct_sa_members: 0,
            remaining_slots: 600,
            already_present_count: 0,
            error: String::new(),
        };
        match self
            .gdrive
            .admin()
            .get_drive_admin_meta(acc, &drv.drive_id)
            .await
        {
            Ok((can_manage, domain_only)) => {
                item.can_manage_members = can_manage;
                item.domain_users_only = domain_only;
            }
            Err(e) => {
                item.error = format!(
                    "检测管理权限失败: {}",
                    sanitize_error_for_log(&e.to_string())
                );
                return item;
            }
        }
        match self
            .gdrive
            .admin()
            .list_drive_permissions(acc, &drv.drive_id)
            .await
        {
            Ok(perms) => {
                item.total_members = perms.len();
                item.group_members = perms
                    .iter()
                    .filter(|p| p.perm_type.eq_ignore_ascii_case("group"))
                    .count();
                item.direct_sa_members = perms
                    .iter()
                    .filter(|p| {
                        p.email_address
                            .to_ascii_lowercase()
                            .ends_with(".iam.gserviceaccount.com")
                    })
                    .count();
                item.remaining_slots = 600usize.saturating_sub(perms.len());
                if !cand_lower.is_empty() {
                    item.already_present_count = perms
                        .iter()
                        .filter(|p| cand_lower.contains(&p.email_address.trim().to_lowercase()))
                        .count();
                }
            }
            Err(e) => {
                item.error = format!(
                    "拉取成员列表失败: {}",
                    sanitize_error_for_log(&e.to_string())
                );
            }
        }
        item
    }
}
