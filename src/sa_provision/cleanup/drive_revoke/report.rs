use super::super::CleanupRunOutput;
use super::DriveRevokeCtx;
use crate::models::{
    DrivePermissionBrief, DriveRecord, SaCleanupReport, SaProvisionStepLog, SaRevokeItem,
};

fn build_revoke_item(
    drv: &DriveRecord,
    perm: DrivePermissionBrief,
    revoked: bool,
    error: String,
) -> SaRevokeItem {
    SaRevokeItem {
        drive_id: drv.drive_id.clone(),
        drive_name: drv.drive_name.clone(),
        permission_id: perm.id,
        perm_type: perm.perm_type,
        email: perm.email_address,
        role: perm.role,
        revoked,
        error,
    }
}

pub(super) fn record_drive_list_error(
    drv: &DriveRecord,
    err: &anyhow::Error,
    out: &mut CleanupRunOutput<'_>,
) {
    out.failure_tracker.block_all_accounts();
    out.report.errors.push(format!(
        "获取网盘「{}」成员列表失败: {}",
        drv.drive_name, err
    ));
}

pub(super) fn record_drive_revoke_dry_run(
    drv: &DriveRecord,
    perm: DrivePermissionBrief,
    report: &mut SaCleanupReport,
) {
    report
        .drive_items
        .push(build_revoke_item(drv, perm, false, String::new()));
}

pub(super) fn record_drive_revoke_success(
    drv: &DriveRecord,
    perm: DrivePermissionBrief,
    report: &mut SaCleanupReport,
) {
    report.drive_revoked += 1;
    report
        .drive_items
        .push(build_revoke_item(drv, perm, true, String::new()));
}

pub(super) fn record_drive_revoke_failure(
    drv: &DriveRecord,
    perm: DrivePermissionBrief,
    rev_ctx: &DriveRevokeCtx<'_>,
    err: &anyhow::Error,
    out: &mut CleanupRunOutput<'_>,
) {
    let is_shared_group = !rev_ctx.ge_trimmed.is_empty()
        && !rev_ctx.is_individual_sa_mode
        && (perm.perm_type.eq_ignore_ascii_case("group")
            || perm
                .email_address
                .trim()
                .eq_ignore_ascii_case(rev_ctx.ge_trimmed));
    if is_shared_group {
        out.failure_tracker.block_all_accounts();
    } else {
        out.failure_tracker.block_email(&perm.email_address);
    }
    let emsg = err.to_string();
    out.report.errors.push(format!(
        "从「{}」收回 {} 失败: {}",
        drv.drive_name, perm.email_address, emsg
    ));
    out.report
        .drive_items
        .push(build_revoke_item(drv, perm, false, emsg));
}

pub(super) fn record_drive_revoke_stage_step(
    dry_run: bool,
    errors_before: usize,
    report: &mut SaCleanupReport,
) {
    let stage_ok = report.errors.len() == errors_before;
    report.steps.push(SaProvisionStepLog {
        stage: "drive_revoke".into(),
        ok: stage_ok,
        message: if dry_run {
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
}

#[cfg(test)]
mod tests {
    use super::{record_drive_revoke_failure, record_drive_revoke_stage_step};
    use crate::models::{
        DrivePermissionBrief, DriveRecord, GoogleAccount, GoogleAuthType, SaCleanupReport,
    };
    use crate::sa_provision::cleanup::context::{CleanupFailureTracker, CleanupRunOutput};
    use crate::sa_provision::cleanup::drive_revoke::DriveRevokeCtx;
    use anyhow::anyhow;
    use chrono::Utc;

    fn sample_admin() -> GoogleAccount {
        GoogleAccount {
            id: "admin".into(),
            name: "Admin".into(),
            email: "admin@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        }
    }

    fn sample_drive() -> DriveRecord {
        DriveRecord {
            drive_id: "drv-1".into(),
            account_id: "admin".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Media Drive".into(),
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
    fn test_record_drive_revoke_failure_group_blocks_all_while_direct_sa_blocks_single() {
        let admin = sample_admin();
        let drv = sample_drive();
        let mut tracker = CleanupFailureTracker::default();
        let mut report = SaCleanupReport::default();
        let mut out = CleanupRunOutput {
            failure_tracker: &mut tracker,
            report: &mut report,
        };
        let rev_ctx = DriveRevokeCtx {
            admin_acc: &admin,
            ge_trimmed: "group@example.com",
            is_individual_sa_mode: false,
            dry_run: false,
        };
        record_drive_revoke_failure(
            &drv,
            DrivePermissionBrief {
                id: "perm-g".into(),
                perm_type: "group".into(),
                role: "reader".into(),
                email_address: "group@example.com".into(),
                display_name: "Group".into(),
            },
            &rev_ctx,
            &anyhow!("403 forbidden"),
            &mut out,
        );
        assert!(tracker.is_email_blocked("any-sa@demo.iam.gserviceaccount.com"));
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.drive_items.len(), 1);
        assert!(!report.drive_items[0].revoked);

        let mut sa_tracker = CleanupFailureTracker::default();
        let mut sa_report = SaCleanupReport::default();
        let mut sa_out = CleanupRunOutput {
            failure_tracker: &mut sa_tracker,
            report: &mut sa_report,
        };
        record_drive_revoke_failure(
            &drv,
            DrivePermissionBrief {
                id: "perm-sa".into(),
                perm_type: "user".into(),
                role: "reader".into(),
                email_address: "sa-1@demo.iam.gserviceaccount.com".into(),
                display_name: "SA 1".into(),
            },
            &rev_ctx,
            &anyhow!("500 backend error"),
            &mut sa_out,
        );
        assert!(sa_tracker.is_email_blocked("sa-1@demo.iam.gserviceaccount.com"));
        assert!(!sa_tracker.is_email_blocked("sa-2@demo.iam.gserviceaccount.com"));
        assert!(sa_tracker.blocks_pool_deletion());
    }

    #[test]
    fn test_record_drive_revoke_stage_step_tracks_ok_and_dry_run_messages() {
        let mut dry_rep = SaCleanupReport {
            drive_matched: 3,
            ..Default::default()
        };
        record_drive_revoke_stage_step(true, 0, &mut dry_rep);
        assert_eq!(dry_rep.steps.len(), 1);
        assert!(dry_rep.steps[0].ok);
        assert!(dry_rep.steps[0].message.contains("预览"));

        let mut live_rep = SaCleanupReport {
            drive_matched: 3,
            drive_revoked: 2,
            errors: vec!["boom".into()],
            ..Default::default()
        };
        record_drive_revoke_stage_step(false, 0, &mut live_rep);
        assert_eq!(live_rep.steps.len(), 1);
        assert!(!live_rep.steps[0].ok);
        assert!(live_rep.steps[0].message.contains("2 / 3"));
    }
}
