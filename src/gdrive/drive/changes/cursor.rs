use super::parsing::should_include_change_for_drive;
use crate::gdrive::drive::{parse_file_json, GdriveDriveClient};
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedDriveBrief {
    pub id: String,
    pub name: String,
}

impl GdriveDriveClient<'_> {
    pub async fn list_accessible_shared_drives(
        &self,
        acc: &GoogleAccount,
    ) -> Result<Vec<SharedDriveBrief>> {
        let mut out = Vec::new();
        let mut page_token = String::new();
        loop {
            let mut q = vec![
                ("pageSize", "100".to_string()),
                ("fields", "nextPageToken,drives(id,name)".to_string()),
            ];
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let drives_url = self.inner.api_url("/drive/v3/drives");
            let val = self.inner.get_json_with_retry(acc, &drives_url, &q).await?;
            if let Some(arr) = val.get("drives").and_then(|v| v.as_array()) {
                for item in arr {
                    if let (Some(id), Some(name)) = (
                        item.get("id").and_then(|v| v.as_str()),
                        item.get("name").and_then(|v| v.as_str()),
                    ) {
                        out.push(SharedDriveBrief {
                            id: id.to_string(),
                            name: name.to_string(),
                        });
                    }
                }
            }
            let next_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if next_token.is_empty() || next_token == page_token {
                break;
            }
            page_token = next_token.to_string();
            self.inner.sleep_list_delay(None).await;
        }
        Ok(out)
    }

    pub async fn get_start_page_token(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
    ) -> Result<String> {
        let mut q = vec![("supportsAllDrives", "true".to_string())];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }
        let start_token_url = self.inner.drive_v3_url("/changes/startPageToken");
        let val = self
            .inner
            .get_json_with_retry(acc, &start_token_url, &q)
            .await?;
        val.get("startPageToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Google Drive 响应缺少 startPageToken"))
    }

    /// Fetch a single node's metadata by ID (used to backfill missing ancestor chains for orphan nodes).
    /// Returns `Ok(None)` if not found (404), trashed, or belongs to a different drive.
    pub async fn fetch_file_node_by_id(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        file_id: &str,
    ) -> Result<Option<CloudNode>> {
        if file_id.trim().is_empty() || file_id == drive_id {
            return Ok(None);
        }
        let url = self.inner.api_url(&format!(
            "/drive/v3/files/{}",
            percent_encoding::utf8_percent_encode(file_id, percent_encoding::NON_ALPHANUMERIC)
        ));
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,driveId,name,parents,mimeType,trashed,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType)"
                    .to_string(),
            ),
        ];
        match self.inner.get_json_with_retry(acc, &url, &q).await {
            Ok(val) => {
                if val
                    .get("trashed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    return Ok(None);
                }
                if !should_include_change_for_drive(drive_id, is_team_drive, Some(&val)) {
                    return Ok(None);
                }
                Ok(parse_file_json(&val, drive_id))
            }
            Err(e) => {
                let es = e.to_string();
                if es.contains("HTTP 404") || es.contains("notFound") {
                    Ok(None)
                } else {
                    Err(e)
                }
            }
        }
    }
}
