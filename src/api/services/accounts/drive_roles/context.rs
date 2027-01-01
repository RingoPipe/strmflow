use super::types::RoleUpdateContext;
use crate::api::services::{internal_service_err, ServiceError};
use crate::drive_role::normalize_drive_role_target;
use crate::engine::SyncCoordinator;

const MAX_DRIVE_ROLE_UPDATE_DRIVES: usize = 500;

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

    let non_empty_drive_count = drive_ids.iter().filter(|s| !s.trim().is_empty()).count();
    if non_empty_drive_count == 0 {
        return Err(ServiceError::BadRequest(
            "请至少选择一个目标共享盘".to_string(),
        ));
    }
    if non_empty_drive_count > MAX_DRIVE_ROLE_UPDATE_DRIVES {
        return Err(ServiceError::BadRequest(format!(
            "单次最多调整 {} 个共享盘的权限",
            MAX_DRIVE_ROLE_UPDATE_DRIVES
        )));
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
        .map_err(internal_service_err)?;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{GoogleAccount, GoogleAuthType};
    use chrono::Utc;

    fn make_acc(id: &str, email: &str, enabled: bool, read_only_lock: bool) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: format!("Acc {}", id),
            email: email.into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled,
            read_only_lock,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn load_and_validate_role_update_context_enforces_all_guards() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("roles_ctx.db")).unwrap();
        db.upsert_account(&make_acc("target-ok", "target@example.com", true, true))
            .await
            .unwrap();
        db.upsert_account(&make_acc("target-no-email", "   ", true, true))
            .await
            .unwrap();
        db.upsert_account(&make_acc("admin-disabled", "ad1@example.com", false, false))
            .await
            .unwrap();
        db.upsert_account(&make_acc("admin-ro", "ad2@example.com", true, true))
            .await
            .unwrap();
        db.upsert_account(&make_acc("admin-rw", "ad3@example.com", true, false))
            .await
            .unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();
        let drives = vec!["td-1".to_string()];

        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-ok",
                "admin-rw",
                &drives,
                "owner"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(&coord, "target-ok", "admin-rw", &[], "viewer")
                .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-ok",
                "admin-rw",
                &["  ".to_string(), "".to_string()],
                "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(&coord, "missing", "admin-rw", &drives, "viewer")
                .await,
            Err(ServiceError::NotFound(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-no-email",
                "admin-rw",
                &drives,
                "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-ok",
                "missing",
                &drives,
                "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-ok",
                "admin-disabled",
                &drives,
                "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord,
                "target-ok",
                "admin-ro",
                &drives,
                "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            load_and_validate_role_update_context(
                &coord, "admin-rw", "admin-rw", &drives, "viewer"
            )
            .await,
            Err(ServiceError::BadRequest(_))
        ));

        let self_org = load_and_validate_role_update_context(
            &coord,
            " admin-rw ",
            " admin-rw ",
            &drives,
            "manager",
        )
        .await
        .ok()
        .unwrap();
        assert_eq!(self_org.norm_role, "organizer");
        assert_eq!(self_org.target_email, "ad3@example.com");

        let ok_ctx = load_and_validate_role_update_context(
            &coord,
            "target-ok",
            "admin-rw",
            &drives,
            "content_manager",
        )
        .await
        .ok()
        .unwrap();
        assert_eq!(ok_ctx.norm_role, "fileOrganizer");
        assert_eq!(ok_ctx.target_acc.id, "target-ok");
        assert_eq!(ok_ctx.admin_acc.id, "admin-rw");

        coord.shutdown_log_writer().await;
    }
}
