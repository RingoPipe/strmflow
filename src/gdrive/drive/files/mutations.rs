use super::parse_file_json;
use crate::gdrive::drive::GdriveDriveClient;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, Result};
use serde_json::json;

impl GdriveDriveClient<'_> {
    /// Moves a Drive item from `old_parent_id` into `new_parent_id` (guarded by `read_only_lock`).
    pub async fn move_file_parent(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let mut q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("addParents", new_parent_id.to_string()),
            ("fields", "id,parents".to_string()),
        ];
        if !old_parent_id.is_empty() && old_parent_id != new_parent_id {
            q.push(("removeParents", old_parent_id.to_string()));
        }
        let url = self
            .inner
            .api_url(&format!("/drive/v3/files/{}", safe_file_id));
        self.inner
            .patch_json_with_retry(acc, &url, &q, &json!({}))
            .await?;
        Ok(())
    }

    /// Renames a Drive item in place (guarded by `read_only_lock`).
    pub async fn rename_file(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,name".to_string()),
        ];
        let url = self
            .inner
            .api_url(&format!("/drive/v3/files/{}", safe_file_id));
        self.inner
            .patch_json_with_retry(acc, &url, &q, &json!({ "name": new_name }))
            .await?;
        Ok(())
    }

    /// Moves a Drive item to Trash (`trashed = true`, recoverable for 30 days; never hard-deletes).
    pub async fn trash_file(&self, acc: &GoogleAccount, file_id: &str) -> Result<()> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,trashed".to_string()),
        ];
        let url = self.inner.drive_v3_url(&format!("/files/{}", safe_file_id));
        self.inner
            .patch_json_with_retry(acc, &url, &q, &json!({ "trashed": true }))
            .await?;
        Ok(())
    }

    /// Creates a new folder under `parent_id` in Google Drive.
    pub async fn create_folder(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<CloudNode> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,name,parents,mimeType,size,md5Checksum,modifiedTime".to_string(),
            ),
        ];
        let body = json!({
            "name": name,
            "mimeType": "application/vnd.google-apps.folder",
            "parents": [pid],
        });
        let url = self.inner.drive_v3_url("/files");
        let val = self
            .inner
            .post_json_with_retry(acc, &url, &q, &body)
            .await?;
        let mut node =
            parse_file_json(&val, drive_id).ok_or_else(|| anyhow!("解析新建文件夹节点信息失败"))?;
        if node.parent_id.is_empty() {
            node.parent_id = pid.to_string();
        }
        Ok(node)
    }

    /// Copies a non-folder Drive file into `dst_parent_id` with optional `new_name`.
    pub async fn copy_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        file_id: &str,
        dst_parent_id: &str,
        new_name: Option<&str>,
    ) -> Result<CloudNode> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let pid = if dst_parent_id.is_empty() {
            drive_id
        } else {
            dst_parent_id
        };
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,name,parents,mimeType,size,md5Checksum,modifiedTime".to_string(),
            ),
        ];
        let mut body = json!({ "parents": [pid] });
        if let Some(n) = new_name.filter(|s| !s.trim().is_empty()) {
            body["name"] = json!(n.trim());
        }
        let url = self
            .inner
            .drive_v3_url(&format!("/files/{}/copy", safe_file_id));
        let val = self
            .inner
            .post_json_with_retry(acc, &url, &q, &body)
            .await?;
        let mut node =
            parse_file_json(&val, drive_id).ok_or_else(|| anyhow!("解析复制文件节点信息失败"))?;
        if node.parent_id.is_empty() {
            node.parent_id = pid.to_string();
        }
        Ok(node)
    }
}
