use super::GdriveAdminClient;
use crate::models::{DrivePermissionBrief, GoogleAccount};
use anyhow::Result;
use serde_json::json;

impl GdriveAdminClient<'_> {
    pub async fn get_drive_admin_meta(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<(bool, bool)> {
        let drive_id = super::validate_drive_or_perm_id(drive_id, "drive_id")?;
        let url = self.inner.api_url(&format!(
            "/drive/v3/drives/{}",
            super::encode_admin_path_segment(drive_id)
        ));
        let val = self
            .inner
            .get_json_with_retry(
                acc,
                &url,
                &[("fields", "id,name,restrictions,capabilities".to_string())],
            )
            .await?;
        let can_manage = val
            .pointer("/capabilities/canManageMembers")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let domain_only = val
            .pointer("/restrictions/domainUsersOnly")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok((can_manage, domain_only))
    }

    pub async fn list_drive_permissions(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<Vec<DrivePermissionBrief>> {
        let drive_id = super::validate_drive_or_perm_id(drive_id, "drive_id")?;
        let url = self.inner.api_url(&format!(
            "/drive/v3/files/{}/permissions",
            super::encode_admin_path_segment(drive_id)
        ));
        let mut out = Vec::new();
        let mut pt = String::new();
        for _ in 0..20 {
            let mut q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("pageSize", "100".to_string()),
                (
                    "fields",
                    "nextPageToken,permissions(id,type,role,emailAddress,displayName)".to_string(),
                ),
            ];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.inner.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("permissions").and_then(|v| v.as_array()) {
                for p in arr {
                    let id = p
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    out.push(DrivePermissionBrief {
                        id,
                        perm_type: p
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        role: p
                            .get("role")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        email_address: p
                            .get("emailAddress")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        display_name: p
                            .get("displayName")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    });
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn create_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_type: &str,
        email: &str,
        role: &str,
    ) -> Result<()> {
        let drive_id = super::validate_drive_or_perm_id(drive_id, "drive_id")?;
        let url = self.inner.api_url(&format!(
            "/drive/v3/files/{}/permissions",
            super::encode_admin_path_segment(drive_id)
        ));
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("sendNotificationEmail", "false".to_string()),
        ];
        let body = json!({
            "type": perm_type,
            "role": role,
            "emailAddress": email.trim(),
        });
        let _ = self
            .inner
            .post_json_with_retry(acc, &url, &q, &body)
            .await?;
        Ok(())
    }

    pub async fn update_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
        role: &str,
    ) -> Result<()> {
        let drive_id = super::validate_drive_or_perm_id(drive_id, "drive_id")?;
        let perm_id = super::validate_drive_or_perm_id(perm_id, "perm_id")?;
        let url = self.inner.api_url(&format!(
            "/drive/v3/files/{}/permissions/{}",
            super::encode_admin_path_segment(drive_id),
            super::encode_admin_path_segment(perm_id)
        ));
        let q = vec![("supportsAllDrives", "true".to_string())];
        let body = json!({ "role": role });
        let _ = self
            .inner
            .patch_json_generic_with_retry(acc, &url, &q, &body)
            .await?;
        Ok(())
    }

    pub async fn delete_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
    ) -> Result<()> {
        let drive_id = super::validate_drive_or_perm_id(drive_id, "drive_id")?;
        let perm_id = super::validate_drive_or_perm_id(perm_id, "perm_id")?;
        let url = self.inner.api_url(&format!(
            "/drive/v3/files/{}/permissions/{}",
            super::encode_admin_path_segment(drive_id),
            super::encode_admin_path_segment(perm_id)
        ));
        let q = vec![("supportsAllDrives", "true".to_string())];
        self.inner.delete_generic_with_retry(acc, &url, &q).await
    }
}
