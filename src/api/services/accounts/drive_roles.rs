use super::super::{bad_request_service_err, ServiceError};
use crate::drive_role::{drive_role_cn_label, drive_role_rank, normalize_drive_role_target};
use crate::engine::SyncCoordinator;
use crate::models::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
pub(in crate::api) struct AccountDriveRoleUpdateItem {
    pub drive_id: String,
    pub drive_name: String,
    pub ok: bool,
    pub action: String,
    pub effective_role: String,
    pub note: String,
    pub error: String,
}

pub(in crate::api) struct AccountDriveRoleUpdateOutcome {
    pub target_account_id: String,
    pub target_email: String,
    pub role: String,
    pub results: Vec<AccountDriveRoleUpdateItem>,
}

struct RoleUpdateContext {
    norm_role: &'static str,
    target_acc: GoogleAccount,
    target_email: String,
    admin_acc: GoogleAccount,
    drive_map: HashMap<String, DriveRecord>,
}

async fn load_and_validate_role_update_context(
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

fn role_update_error_item(
    drive_id: String,
    drive_name: String,
    error: String,
) -> AccountDriveRoleUpdateItem {
    AccountDriveRoleUpdateItem {
        drive_id,
        drive_name,
        ok: false,
        action: "error".into(),
        effective_role: String::new(),
        note: String::new(),
        error,
    }
}

async fn apply_drive_role_change(
    coord: &SyncCoordinator,
    ctx: &RoleUpdateContext,
    drive_id: &str,
    direct_perm: Option<&DrivePermissionBrief>,
) -> Result<(String, String), String> {
    if ctx.norm_role == "remove" {
        if let Some(perm) = direct_perm {
            coord
                .gdrive
                .admin()
                .delete_drive_permission(&ctx.admin_acc, drive_id, &perm.id)
                .await
                .map_err(|e| format!("移除直加权限失败: {}", e))?;
            Ok(("removed".into(), String::new()))
        } else {
            Ok((
                "not_direct".into(),
                "未找到该账号的个人直加记录（如仍有访问权，说明权限继承自 Google 群组）".into(),
            ))
        }
    } else if let Some(perm) = direct_perm {
        if perm.role.eq_ignore_ascii_case(ctx.norm_role) {
            Ok(("unchanged".into(), String::new()))
        } else {
            coord
                .gdrive
                .admin()
                .update_drive_permission(&ctx.admin_acc, drive_id, &perm.id, ctx.norm_role)
                .await
                .map_err(|e| format!("更新共享盘角色失败: {}", e))?;
            Ok(("updated".into(), String::new()))
        }
    } else {
        coord
            .gdrive
            .admin()
            .create_drive_permission(
                &ctx.admin_acc,
                drive_id,
                "user",
                &ctx.target_email,
                ctx.norm_role,
            )
            .await
            .map_err(|e| format!("直加到共享盘失败: {}", e))?;
        Ok(("created".into(), String::new()))
    }
}

async fn update_single_drive_role(
    coord: &SyncCoordinator,
    ctx: &RoleUpdateContext,
    drv: &DriveRecord,
    target_email_low: &str,
) -> AccountDriveRoleUpdateItem {
    if !drv.is_team_drive {
        return role_update_error_item(
            drv.drive_id.clone(),
            drv.drive_name.clone(),
            "仅共享云端硬盘支持调整成员角色".into(),
        );
    }

    let perms = match coord
        .gdrive
        .admin()
        .list_drive_permissions(&ctx.admin_acc, &drv.drive_id)
        .await
    {
        Ok(p) => p,
        Err(e) => {
            return role_update_error_item(
                drv.drive_id.clone(),
                drv.drive_name.clone(),
                format!(
                    "读取共享盘成员失败（请确认管理员拥有 organizer 权限）: {}",
                    e
                ),
            );
        }
    };

    let direct_perm = perms.iter().find(|p| {
        p.perm_type.eq_ignore_ascii_case("user")
            && p.email_address.trim().to_lowercase() == target_email_low
    });

    let (action, mut note) = match apply_drive_role_change(coord, ctx, &drv.drive_id, direct_perm)
        .await
    {
        Ok(pair) => pair,
        Err(op_err) => {
            return role_update_error_item(drv.drive_id.clone(), drv.drive_name.clone(), op_err);
        }
    };

    if matches!(action.as_str(), "created" | "updated" | "removed") {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    }

    let probed = coord
        .gdrive
        .drive()
        .probe_account_drive_role(&ctx.target_acc, &drv.drive_id, true)
        .await;
    let _ = coord.db.upsert_account_drive_role(&probed).await;

    if drive_role_rank(&probed.role) > drive_role_rank(ctx.norm_role) {
        note = format!(
            "云端实际生效角色为 {}（高于目标角色，可能继承自所属 Google 群组，Google Drive 按个人与群组取最高权限）",
            drive_role_cn_label(&probed.role)
        );
    }

    AccountDriveRoleUpdateItem {
        drive_id: drv.drive_id.clone(),
        drive_name: drv.drive_name.clone(),
        ok: true,
        action,
        effective_role: probed.role,
        note,
        error: String::new(),
    }
}

pub(in crate::api) async fn update_account_drive_roles_service(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<AccountDriveRoleUpdateOutcome, ServiceError> {
    let ctx =
        load_and_validate_role_update_context(coord, target_id, admin_account_id, drive_ids, role)
            .await?;

    let mut seen_ids = HashSet::new();
    let mut results: Vec<AccountDriveRoleUpdateItem> = Vec::new();
    let target_email_low = ctx.target_email.to_lowercase();

    for raw_did in drive_ids {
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
