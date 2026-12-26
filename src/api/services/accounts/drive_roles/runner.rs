use super::context::load_and_validate_role_update_context;
use super::mutate::update_single_drive_role;
use super::types::{
    role_update_error_item, AccountDriveRoleUpdateItem, AccountDriveRoleUpdateOutcome,
};
use crate::api::services::ServiceError;
use crate::engine::SyncCoordinator;
use crate::models::mask_email;
use std::collections::HashSet;

pub(in crate::api) async fn update_account_drive_roles_service(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<AccountDriveRoleUpdateOutcome, ServiceError> {
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }
    let ctx =
        load_and_validate_role_update_context(coord, target_id, admin_account_id, drive_ids, role)
            .await?;

    let mut seen_ids = HashSet::new();
    let mut results: Vec<AccountDriveRoleUpdateItem> = Vec::new();
    let target_email_low = ctx.target_email.to_lowercase();

    for raw_did in drive_ids {
        if coord.is_shutting_down() {
            if results.is_empty() {
                return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
            }
            break;
        }
        let did = raw_did.trim();
        if did.is_empty() || !seen_ids.insert(did.to_string()) {
            continue;
        }
        let Some(drv) = ctx.drive_map.get(did) else {
            results.push(role_update_error_item(
                did.to_string(),
                did.to_string(),
                "共享盘不存在".into(),
            ));
            continue;
        };
        results.push(update_single_drive_role(coord, &ctx, drv, &target_email_low).await);
    }

    let ok_count = results.iter().filter(|r| r.ok).count();
    coord.emit_log(
        if ok_count == results.len() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "DrivePerm",
        format!(
            "管理员「{}」调整账号「{}」在 {} 个共享盘的云端角色为 {}（成功 {}/{}）",
            ctx.admin_acc.name,
            ctx.target_acc.name,
            results.len(),
            ctx.norm_role,
            ok_count,
            results.len()
        ),
    );

    Ok(AccountDriveRoleUpdateOutcome {
        target_account_id: ctx.target_acc.id,
        target_email: mask_email(&ctx.target_acc.email),
        role: ctx.norm_role.to_string(),
        results,
    })
}
