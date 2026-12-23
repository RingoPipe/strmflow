use super::types::RoleUpdateContext;
use crate::api::services::{bad_request_service_err, ServiceError};
use crate::drive_role::normalize_drive_role_target;
use crate::engine::SyncCoordinator;

pub(super) async fn load_and_validate_role_update_context(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<RoleUpdateContext, ServiceError> {
    let norm_role = normalize_drive_role_target(role).ok_or_else(|| {
        ServiceError::BadRequest(
            "无效的目标角色，仅支持 reader / commenter / writer / fileOrganizer / organizer / remove"
                .to_string(),
        )
    })?;

    if drive_ids.is_empty() {
        return Err(ServiceError::BadRequest(
            "请至少选择一个目标共享盘".to_string(),
        ));
    }

    let target_id_trimmed = target_id.trim().to_string();
    let admin_id_trimmed = admin_account_id.trim().to_string();
    let (target_acc_opt, admin_acc_opt, all_drives) = coord
        .db
        .run_blocking(move |db| {
            let target_acc = db.get_account(&target_id_trimmed)?;
            let admin_acc = db.get_account(&admin_id_trimmed)?;
            let all_drives = db.list_drives()?;
            Ok((target_acc, admin_acc, all_drives))
        })
        .await
        .map_err(bad_request_service_err)?;

    let target_acc =
        target_acc_opt.ok_or_else(|| ServiceError::NotFound("未找到目标账号".to_string()))?;
    let target_email = target_acc.email.trim().to_string();
    if target_email.is_empty() {
        return Err(ServiceError::BadRequest(
            "目标账号缺少邮箱地址，无法在共享盘中配置权限".to_string(),
        ));
    }

    let admin_acc = admin_acc_opt
        .ok_or_else(|| ServiceError::BadRequest("未找到指定的共享盘管理员账号".to_string()))?;
    if !admin_acc.enabled {
        return Err(ServiceError::BadRequest(
            "指定的共享盘管理员账号已禁用，请先启用或更换其他管理员".to_string(),
        ));
    }
    if admin_acc.read_only_lock {
        return Err(ServiceError::BadRequest(format!(
            "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
            admin_acc.name
        )));
    }
    if target_acc.id == admin_acc.id && norm_role != "organizer" {
        return Err(ServiceError::BadRequest(
            "不能使用账号自身降级或移除自己的管理员权限，请改选其他共享盘管理员操作".to_string(),
        ));
    }

    let drive_map = all_drives
        .into_iter()
        .map(|d| (d.drive_id.clone(), d))
        .collect();
    Ok(RoleUpdateContext {
        norm_role,
        target_acc,
        target_email,
        admin_acc,
        drive_map,
    })
}
