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
