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

#[cfg(test)]
mod tests {
    use super::{build_drive_revoke_targets, select_target_drives};
    use crate::models::DriveRecord;
    use crate::sa_provision::cleanup::context::CleanupTargets;
    use std::collections::HashSet;

    fn sample_drive(id: &str, name: &str) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            account_id: "admin".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: crate::models::CloudProviderType::GoogleDrive,
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn test_build_drive_revoke_targets_respects_individual_sa_mode_and_empty_guard() {
        let emails: HashSet<String> = ["sa-1@demo.iam.gserviceaccount.com".to_string()]
            .into_iter()
            .collect();

        let pool_targets = CleanupTargets {
            ge_trimmed: "Team@Example.COM",
            is_free_group: false,
            is_individual_sa_mode: false,
            accounts: &[],
            emails_lower: &emails,
        };
        let resolved = build_drive_revoke_targets(&pool_targets).unwrap();
        assert!(resolved.contains("sa-1@demo.iam.gserviceaccount.com"));
        assert!(resolved.contains("team@example.com"));

        let individual_targets = CleanupTargets {
            ge_trimmed: "Team@Example.COM",
            is_free_group: false,
            is_individual_sa_mode: true,
            accounts: &[],
            emails_lower: &emails,
        };
        let resolved_indiv = build_drive_revoke_targets(&individual_targets).unwrap();
        assert!(resolved_indiv.contains("sa-1@demo.iam.gserviceaccount.com"));
        assert!(
            !resolved_indiv.contains("team@example.com"),
            "individual SA mode must never target the shared group email"
        );

        let empty_emails = HashSet::new();
        let empty_targets = CleanupTargets {
            ge_trimmed: "",
            is_free_group: false,
            is_individual_sa_mode: false,
            accounts: &[],
            emails_lower: &empty_emails,
        };
        assert!(build_drive_revoke_targets(&empty_targets).is_err());
    }

    #[test]
    fn test_select_target_drives_trims_preserves_order_and_skips_unknown() {
        let all = vec![
            sample_drive("drv-a", "Drive A"),
            sample_drive("drv-b", "Drive B"),
        ];
        let selected =
            select_target_drives(&[" drv-b ".into(), "missing".into(), "drv-a".into()], &all);
        let ids: Vec<&str> = selected.iter().map(|d| d.drive_id.as_str()).collect();
        assert_eq!(ids, vec!["drv-b", "drv-a"]);
    }
}
