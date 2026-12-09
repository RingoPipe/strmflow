use super::{GoogleDriveHub, PoolErrorKind};
use crate::models::{AccountDriveRole, CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedDriveBrief {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct DriveChangeEntry {
    pub file_id: String,
    pub removed_or_trashed: bool,
    pub node: Option<CloudNode>,
}

#[derive(Debug, Clone)]
pub struct WatchRegistration {
    pub channel_id: String,
    pub resource_id: String,
    pub expiration_ms: i64,
}

impl GoogleDriveHub {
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
            let drives_url = self.api_url("/drive/v3/drives");
            let val = self.get_json_with_retry(acc, &drives_url, &q).await?;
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
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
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
        let start_token_url = self.api_url("/drive/v3/changes/startPageToken");
        let val = self.get_json_with_retry(acc, &start_token_url, &q).await?;
        val.get("startPageToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Google Drive 响应缺少 startPageToken"))
    }

    pub(crate) fn check_incomplete_search(
        val: &serde_json::Value,
        ctx_label: &str,
        page_num: usize,
    ) -> Result<()> {
        if val
            .get("incompleteSearch")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            bail!(
                "{} 第 {} 页收到 Google Drive incompleteSearch=true（结果不完整），已中止以防止覆盖本地目录树",
                ctx_label,
                page_num
            );
        }
        Ok(())
    }

    pub(crate) fn should_include_change_for_drive(
        drive_id: &str,
        is_team_drive: bool,
        file_obj: Option<&serde_json::Value>,
    ) -> bool {
        let Some(f) = file_obj else {
            return true;
        };
        let file_drive_id = f
            .get("driveId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        if is_team_drive && drive_id != "root" {
            // Shared drive query already scopes by driveId; only reject explicit mismatch
            file_drive_id.is_empty() || file_drive_id == drive_id
        } else {
            // My Drive ("root") must exclude items belonging to any Shared Drive
            file_drive_id.is_empty()
        }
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
        let url = self.api_url(&format!(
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
        match self.get_json_with_retry(acc, &url, &q).await {
            Ok(val) => {
                if val
                    .get("trashed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    return Ok(None);
                }
                if !Self::should_include_change_for_drive(drive_id, is_team_drive, Some(&val)) {
                    return Ok(None);
                }
                Ok(Self::parse_file_json(&val, drive_id))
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

    /// Millisecond-grade Cursor Catch-up Incremental Sync (`Changes.List`)
    pub async fn fetch_incremental_changes(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        start_page_token: &str,
    ) -> Result<(String, Vec<DriveChangeEntry>)> {
        self.fetch_incremental_changes_with_progress(
            acc,
            drive_id,
            is_team_drive,
            start_page_token,
            None,
            |_, _| {},
        )
        .await
    }

    pub async fn fetch_incremental_changes_with_progress<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        start_page_token: &str,
        max_pages: Option<usize>,
        mut on_page: F,
    ) -> Result<(String, Vec<DriveChangeEntry>)>
    where
        F: FnMut(usize, usize),
    {
        if start_page_token.trim().is_empty() {
            bail!("网盘尚未初始化变更游标，请先执行一次全量拉取");
        }
        let mut page_token = start_page_token.to_string();
        let mut new_start_token = start_page_token.to_string();
        let mut changes = Vec::new();
        let mut pages = 0usize;

        loop {
            let mut q = vec![
                ("pageToken", page_token.clone()),
                ("pageSize", "1000".to_string()),
                ("includeRemoved", "true".to_string()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,driveId,name,parents,mimeType,trashed,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType)))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("restrictToMyDrive", "true".to_string()));
            }

            let changes_url = self.api_url("/drive/v3/changes");
            let val = self.get_json_with_retry(acc, &changes_url, &q).await?;
            pages += 1;
            if let Some(arr) = val.get("changes").and_then(|v| v.as_array()) {
                for ch in arr {
                    let Some(fid) = ch.get("fileId").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let removed_flag = ch.get("removed").and_then(|v| v.as_bool()).unwrap_or(false);
                    let file_obj = ch.get("file");
                    if !Self::should_include_change_for_drive(drive_id, is_team_drive, file_obj) {
                        continue;
                    }
                    let trashed_flag = file_obj
                        .and_then(|f| f.get("trashed"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if removed_flag || trashed_flag || file_obj.is_none() {
                        changes.push(DriveChangeEntry {
                            file_id: fid.to_string(),
                            removed_or_trashed: true,
                            node: None,
                        });
                    } else if let Some(f) = file_obj {
                        if let Some(node) = Self::parse_file_json(f, drive_id) {
                            changes.push(DriveChangeEntry {
                                file_id: fid.to_string(),
                                removed_or_trashed: false,
                                node: Some(node),
                            });
                        }
                    }
                }
            }
            on_page(pages, changes.len());

            if let Some(nst) = val.get("newStartPageToken").and_then(|v| v.as_str()) {
                new_start_token = nst.to_string();
            }
            if let Some(npt) = val.get("nextPageToken").and_then(|v| v.as_str()) {
                if !npt.is_empty() {
                    if let Some(limit) = max_pages {
                        if pages >= limit {
                            bail!(
                                "INCREMENTAL_BACKLOG_OVERFLOW: 待追平变更超过 {} 页（已累计 {} 条）",
                                pages,
                                changes.len()
                            );
                        }
                    }
                    page_token = npt.to_string();
                    continue;
                }
            }
            break;
        }
        Ok((new_start_token, changes))
    }

    pub async fn register_watch_channel(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let channel_id = uuid::Uuid::new_v4().to_string();
        let exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;

        let mut q = vec![
            ("pageToken", page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }

        let watch_url = self.api_url("/drive/v3/changes/watch");
        let resp = self
            .get_client()
            .post(&watch_url)
            .bearer_auth(&token)
            .query(&q)
            .json(&json!({
                "id": channel_id,
                "type": "web_hook",
                "address": callback_url,
                "token": channel_token,
                "expiration": exp_ms,
            }))
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            tracing::warn!(
                drive_id = %drive_id,
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&body, 512),
                "Changes.Watch registration returned non-success status"
            );
            match Self::extract_google_api_error_summary(&body) {
                Some(summary) => bail!(
                    "注册 Google Push 通知通道失败 (HTTP {})：{}",
                    status.as_u16(),
                    summary
                ),
                None => bail!("注册 Google Push 通知通道失败 (HTTP {})", status.as_u16()),
            }
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let res_id = val
            .get("resourceId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let final_exp = val
            .get("expiration")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| v.as_i64())
            })
            .unwrap_or(exp_ms);
        Ok(WatchRegistration {
            channel_id,
            resource_id: res_id,
            expiration_ms: final_exp,
        })
    }

    pub async fn stop_watch_channel(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        if channel_id.is_empty() || resource_id.is_empty() {
            return Ok(());
        }
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let stop_url = self.api_url("/drive/v3/channels/stop");
        let _ = self
            .get_client()
            .post(&stop_url)
            .bearer_auth(&token)
            .json(&json!({
                "id": channel_id,
                "resourceId": resource_id,
            }))
            .send()
            .await;
        Ok(())
    }

    pub async fn download_file_bytes(&self, acc: &GoogleAccount, file_id: &str) -> Result<Vec<u8>> {
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        #[cfg(test)]
        let file_url = {
            let base = self.state.lock().test_drive_api_base.clone();
            match base {
                Some(b) => format!("{}/files/{}", b.trim_end_matches('/'), file_id),
                None => self.api_url(&format!("/drive/v3/files/{}", file_id)),
            }
        };
        #[cfg(not(test))]
        let file_url = self.api_url(&format!("/drive/v3/files/{}", file_id));
        let resp = self
            .get_client()
            .get(&file_url)
            .bearer_auth(&token)
            .query(&[("alt", "media"), ("supportsAllDrives", "true")])
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            tracing::warn!(
                file_id = %file_id,
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&txt, 512),
                "Google Drive file download returned non-success status"
            );
            match Self::extract_google_api_error_summary(&txt) {
                Some(summary) => bail!("下载云端文件失败 (HTTP {})：{}", status.as_u16(), summary),
                None => bail!("下载云端文件失败 (HTTP {})", status.as_u16()),
            }
        }
        Ok(resp.bytes().await?.to_vec())
    }

    /// Uploads or overwrites a metadata file back to Google Drive!
    /// Strictly guarded by `account.read_only_lock` AND never touches video files or deletes anything!
    pub async fn upload_metadata_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        content: &[u8],
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护，禁止上传元数据至 Google Drive。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let mime = mime_guess::from_path(file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let boundary = format!("strmflow_boundary_{}", uuid::Uuid::new_v4().simple());
        let meta_json = if existing_file_id.is_some() {
            json!({ "name": file_name })
        } else {
            json!({ "name": file_name, "parents": [parent_id] })
        };

        let mut body = Vec::with_capacity(content.len() + 512);
        body.extend_from_slice(
            format!(
                "--{b}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{b}\r\nContent-Type: {mime}\r\n\r\n",
                b = boundary,
                meta = meta_json,
                mime = mime
            )
            .as_bytes(),
        );
        body.extend_from_slice(content);
        body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

        let client = self.get_client();
        let req = if let Some(fid) = existing_file_id {
            client.patch(self.api_url(&format!(
                "/upload/drive/v3/files/{}?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                fid
            )))
        } else {
            client.post(self.api_url(
                "/upload/drive/v3/files?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
            ))
        };

        let resp = req
            .bearer_auth(&token)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={}", boundary),
            )
            .body(body)
            .send()
            .await?;

        let status = resp.status();
        let txt = resp.text().await?;
        if !status.is_success() {
            tracing::warn!(
                drive_id = %drive_id,
                file_name = %file_name,
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&txt, 512),
                "Google Drive metadata upload returned non-success status"
            );
            match Self::extract_google_api_error_summary(&txt) {
                Some(summary) => {
                    bail!("上传元数据文件失败 (HTTP {})：{}", status.as_u16(), summary)
                }
                None => bail!("上传元数据文件失败 (HTTP {})", status.as_u16()),
            }
        }
        let val: serde_json::Value = serde_json::from_str(&txt)?;
        Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("解析已上传的元数据节点信息失败"))
    }

    /// Moves a Drive item from `old_parent_id` into `new_parent_id` (guarded by `read_only_lock`).
    pub async fn move_file_parent(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        let mut q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("addParents", new_parent_id.to_string()),
            ("fields", "id,parents".to_string()),
        ];
        if !old_parent_id.is_empty() && old_parent_id != new_parent_id {
            q.push(("removeParents", old_parent_id.to_string()));
        }
        let url = self.api_url(&format!("/drive/v3/files/{}", file_id));
        self.patch_json_with_retry(acc, &url, &q, &json!({}))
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
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,name".to_string()),
        ];
        let url = self.api_url(&format!("/drive/v3/files/{}", file_id));
        self.patch_json_with_retry(acc, &url, &q, &json!({ "name": new_name }))
            .await?;
        Ok(())
    }

    /// Moves a Drive item to Trash (`trashed = true`, recoverable for 30 days; never hard-deletes).
    pub async fn trash_file(&self, acc: &GoogleAccount, file_id: &str) -> Result<()> {
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,trashed".to_string()),
        ];
        let url = self.api_url(&format!("/drive/v3/files/{}", file_id));
        self.patch_json_with_retry(acc, &url, &q, &json!({ "trashed": true }))
            .await?;
        Ok(())
    }

    /// Live cloud folder listing: fetches all non-trashed direct children of `folder_id`.
    pub async fn list_live_folder_children(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let pid = if folder_id.is_empty() {
            drive_id
        } else {
            folder_id
        };
        let safe_id = pid.replace('\'', "\\'");
        let mut nodes = Vec::new();
        let mut page_token = String::new();
        for _ in 0..20 {
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", format!("'{}' in parents and trashed = false", safe_id)),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let files_url = self.api_url("/drive/v3/files");
            let val = self.get_json_with_retry(acc, &files_url, &q).await?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(mut node) = Self::parse_file_json(f, drive_id) {
                        if node.parent_id.is_empty() {
                            node.parent_id = pid.to_string();
                        }
                        nodes.push(node);
                    }
                }
            }
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
        }
        nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        Ok(nodes)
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
        let url = self.drive_v3_url("/files");
        let val = self.post_json_with_retry(acc, &url, &q, &body).await?;
        let mut node = Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("解析新建文件夹节点信息失败"))?;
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
        let url = self.drive_v3_url(&format!("/files/{}/copy", file_id));
        let val = self.post_json_with_retry(acc, &url, &q, &body).await?;
        let mut node = Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("解析复制文件节点信息失败"))?;
        if node.parent_id.is_empty() {
            node.parent_id = pid.to_string();
        }
        Ok(node)
    }

    /// Live cloud check: returns true if `folder_id` currently has any non-trashed direct child.
    pub async fn has_any_live_child(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        let safe_id = folder_id.replace('\'', "\\'");
        let mut q = vec![
            ("pageSize", "1".to_string()),
            ("q", format!("'{}' in parents and trashed = false", safe_id)),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
            ("fields", "files(id)".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("corpora", "drive".to_string()));
            q.push(("driveId", drive_id.to_string()));
        } else {
            q.push(("corpora", "user".to_string()));
        }
        let files_url = self.api_url("/drive/v3/files");
        let val = self.get_json_with_retry(acc, &files_url, &q).await?;
        let has = val
            .get("files")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        Ok(has)
    }

    pub(super) fn parse_file_json(f: &serde_json::Value, drive_id: &str) -> Option<CloudNode> {
        let id = f.get("id")?.as_str()?.to_string();
        let name = f.get("name")?.as_str().unwrap_or_default().to_string();
        let raw_mime = f
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let shortcut_target_id = f
            .pointer("/shortcutDetails/targetId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let shortcut_target_mime = f
            .pointer("/shortcutDetails/targetMimeType")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        let effective_mime = if raw_mime == "application/vnd.google-apps.shortcut"
            && !shortcut_target_mime.is_empty()
        {
            shortcut_target_mime.as_str()
        } else {
            raw_mime
        };
        let is_dir = effective_mime == "application/vnd.google-apps.folder";

        let parent_id = f
            .get("parents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or(if drive_id == "root" { "root" } else { "" })
            .to_string();

        let size = f
            .get("size")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| v.as_i64())
            })
            .unwrap_or(0);
        let md5_checksum = f
            .get("md5Checksum")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let modified_time = f
            .get("modifiedTime")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp())
            .unwrap_or(0);

        Some(CloudNode {
            id,
            drive_id: drive_id.to_string(),
            parent_id,
            name,
            mime_type: effective_mime.to_string(),
            is_dir,
            size,
            md5_checksum,
            modified_time,
            shortcut_target_id,
            shortcut_target_mime,
            trashed: false,
        })
    }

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

    /// Probes an account's real Google Drive role/capabilities on a specific drive.
    pub async fn probe_account_drive_role(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
    ) -> AccountDriveRole {
        let now = Utc::now();
        let res = if is_team_drive && drive_id != "root" {
            let url = self.api_url(&format!("/drive/v3/drives/{}", drive_id));
            let q = vec![("fields", "id,name,capabilities".to_string())];
            self.get_json_with_retry(acc, &url, &q).await
        } else {
            let url = self.api_url(&format!("/drive/v3/files/{}", drive_id));
            let q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("fields", "id,name,capabilities".to_string()),
            ];
            self.get_json_with_retry(acc, &url, &q).await
        };

        match res {
            Ok(val) => {
                let caps = val.get("capabilities").unwrap_or(&serde_json::Value::Null);
                let (role, can_read, can_upload, can_trash_move) =
                    Self::classify_drive_capabilities(caps, is_team_drive);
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
                let kind = Self::classify_error(&msg);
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
