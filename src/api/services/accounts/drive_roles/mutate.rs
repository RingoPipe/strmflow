use super::super::sanitize_upstream_error_snippet;
use super::types::{role_update_error_item, AccountDriveRoleUpdateItem, RoleUpdateContext};
use crate::drive_role::{drive_role_cn_label, drive_role_rank};
use crate::engine::SyncCoordinator;
use crate::models::{DrivePermissionBrief, DriveRecord};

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
                .map_err(|e| {
                    format!(
                        "移除直加权限失败: {}",
                        sanitize_upstream_error_snippet(&e.to_string())
                    )
                })?;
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
                .map_err(|e| {
                    format!(
                        "更新共享盘角色失败: {}",
                        sanitize_upstream_error_snippet(&e.to_string())
                    )
                })?;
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
            .map_err(|e| {
                format!(
                    "直加到共享盘失败: {}",
                    sanitize_upstream_error_snippet(&e.to_string())
                )
            })?;
        Ok(("created".into(), String::new()))
    }
}

pub(super) async fn update_single_drive_role(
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
                    sanitize_upstream_error_snippet(&e.to_string())
                ),
            );
        }
    };

    if coord.is_shutting_down() {
        return role_update_error_item(
            drv.drive_id.clone(),
            drv.drive_name.clone(),
            "服务正在关闭，已中止共享盘权限变更".into(),
        );
    }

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
        let mut shutdown_rx = coord.shutdown_rx();
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {}
            _ = tokio::time::sleep(std::time::Duration::from_millis(600)) => {}
        }
    }

    if coord.is_shutting_down() {
        return AccountDriveRoleUpdateItem {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            ok: true,
            action,
            effective_role: String::new(),
            note: if note.is_empty() {
                "服务正在关闭，已跳过变更后的云端角色回查".into()
            } else {
                note
            },
            error: String::new(),
        };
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
