use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::{classify_drive_scoped_error, PoolErrorKind};
use crate::models::{AccountDriveRole, GoogleAccount};
use chrono::Utc;

/// Maps Google Drive `capabilities` object into `(role, can_read, can_upload, can_trash_move)`.
pub fn classify_drive_capabilities(
    caps: &serde_json::Value,
    is_team_drive: bool,
) -> (String, bool, bool, bool) {
    let b = |k: &str| caps.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    let can_manage = b("canManageMembers");
    let can_trash =
        b("canTrashChildren") || b("canDeleteChildren") || b("canMoveChildrenWithinDrive");
    let can_add = b("canAddChildren");
    let can_comment = b("canComment");
    let can_edit = b("canEdit");

    if is_team_drive {
        if can_manage {
            ("manager".to_string(), true, true, true)
        } else if can_trash {
            ("content_manager".to_string(), true, true, true)
        } else if can_add {
            ("contributor".to_string(), true, true, false)
        } else if can_comment {
            ("commenter".to_string(), true, false, false)
        } else {
            ("viewer".to_string(), true, false, false)
        }
    } else if can_trash || can_edit {
        ("manager".to_string(), true, true, true)
    } else if can_add {
        ("contributor".to_string(), true, true, false)
    } else if can_comment {
        ("commenter".to_string(), true, false, false)
    } else {
        ("viewer".to_string(), true, false, false)
    }
}

impl GdriveDriveClient<'_> {
    /// Probes an account's real Google Drive role/capabilities on a specific drive.
    pub async fn probe_account_drive_role(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
    ) -> AccountDriveRole {
        let now = Utc::now();
        let safe_drive_id =
            match crate::gdrive::drive::validate_and_encode_drive_id(drive_id, "drive_id") {
                Ok(id) => id,
                Err(e) => {
                    return AccountDriveRole {
                        account_id: acc.id.clone(),
                        drive_id: drive_id.to_string(),
                        role: "error".to_string(),
                        can_read: false,
                        can_upload: false,
                        can_trash_move: false,
                        error: e.to_string().chars().take(180).collect(),
                        checked_at: now,
                    };
                }
            };
        let res = if is_team_drive && drive_id != "root" {
            let url = self
                .inner
                .api_url(&format!("/drive/v3/drives/{}", safe_drive_id));
            let q = vec![("fields", "id,name,capabilities".to_string())];
            self.inner.get_json_with_retry(acc, &url, &q).await
        } else {
            let url = self
                .inner
                .api_url(&format!("/drive/v3/files/{}", safe_drive_id));
            let q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("fields", "id,name,capabilities".to_string()),
            ];
            self.inner.get_json_with_retry(acc, &url, &q).await
        };

        match res {
            Ok(val) => {
                let caps = val.get("capabilities").unwrap_or(&serde_json::Value::Null);
                let (role, can_read, can_upload, can_trash_move) =
                    classify_drive_capabilities(caps, is_team_drive);
                AccountDriveRole {
                    account_id: acc.id.clone(),
                    drive_id: drive_id.to_string(),
                    role,
                    can_read,
                    can_upload,
                    can_trash_move,
                    error: String::new(),
                    checked_at: now,
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let kind = classify_drive_scoped_error(&msg);
                let role = if kind == PoolErrorKind::DriveDenied {
                    "no_access".to_string()
                } else {
                    "error".to_string()
                };
                AccountDriveRole {
                    account_id: acc.id.clone(),
                    drive_id: drive_id.to_string(),
                    role,
                    can_read: false,
                    can_upload: false,
                    can_trash_move: false,
                    error: msg.chars().take(180).collect(),
                    checked_at: now,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::classify_drive_capabilities;
    use serde_json::json;

    #[test]
    fn test_classify_drive_capabilities_team_drive_tiers() {
        assert_eq!(
            classify_drive_capabilities(&json!({ "canManageMembers": true }), true),
            ("manager".to_string(), true, true, true)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canTrashChildren": true }), true),
            ("content_manager".to_string(), true, true, true)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canMoveChildrenWithinDrive": true }), true),
            ("content_manager".to_string(), true, true, true)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canAddChildren": true }), true),
            ("contributor".to_string(), true, true, false)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canComment": true }), true),
            ("commenter".to_string(), true, false, false)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({}), true),
            ("viewer".to_string(), true, false, false)
        );
    }

    #[test]
    fn test_classify_drive_capabilities_my_drive_tiers() {
        assert_eq!(
            classify_drive_capabilities(&json!({ "canEdit": true }), false),
            ("manager".to_string(), true, true, true)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canDeleteChildren": true }), false),
            ("manager".to_string(), true, true, true)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canAddChildren": true }), false),
            ("contributor".to_string(), true, true, false)
        );
        assert_eq!(
            classify_drive_capabilities(&json!({ "canComment": true }), false),
            ("commenter".to_string(), true, false, false)
        );
        assert_eq!(
            classify_drive_capabilities(&serde_json::Value::Null, false),
            ("viewer".to_string(), true, false, false)
        );
    }
}
