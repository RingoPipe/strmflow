use super::super::http::{read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_JSON_RESPONSE_BYTES};
use super::super::{ControlledTokenOutcome, GoogleDriveHub, PoolErrorKind, RequestAbortCtx};
use super::{is_retryable_transfer_status, TRANSFER_MAX_RETRIES};
use crate::job_control::JobControl;
use crate::models::{AccountDriveRole, CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use chrono::{DateTime, Utc};
use serde_json::json;

#[derive(Clone, Copy)]
pub struct MetadataUploadSpec<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
    pub content: &'a [u8],
    pub control: Option<&'a JobControl>,
}

impl GoogleDriveHub {
    /// Uploads or overwrites a metadata file on Google Drive.
    /// Guarded by `account.read_only_lock`; never modifies video files or deletes remote files.
    pub async fn upload_metadata_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        content: &[u8],
    ) -> Result<CloudNode> {
        self.upload_metadata_file_controlled(
            acc,
            MetadataUploadSpec {
                drive_id,
                parent_id,
                existing_file_id,
                file_name,
                content,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_metadata_file_controlled(
        &self,
        acc: &GoogleAccount,
        spec: MetadataUploadSpec<'_>,
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护，禁止上传元数据至 Google Drive。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        let abort_ctx = spec.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let mime = mime_guess::from_path(spec.file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let boundary = format!("strmflow_boundary_{}", uuid::Uuid::new_v4().simple());
        let meta_json = if spec.existing_file_id.is_some() {
            json!({ "name": spec.file_name })
        } else {
            json!({ "name": spec.file_name, "parents": [spec.parent_id] })
        };

        let mut raw_body = Vec::with_capacity(spec.content.len() + 512);
        raw_body.extend_from_slice(
            format!(
                "--{b}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{b}\r\nContent-Type: {mime}\r\n\r\n",
                b = boundary,
                meta = meta_json,
                mime = mime
            )
            .as_bytes(),
        );
        raw_body.extend_from_slice(spec.content);
        raw_body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
        let body = Bytes::from(raw_body);

        let content_type = format!("multipart/related; boundary={}", boundary);
        let (method_label, url) = if let Some(fid) = spec.existing_file_id {
            (
                "PATCH",
                self.api_url(&format!(
                    "/upload/drive/v3/files/{}?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                    fid
                )),
            )
        } else {
            (
                "POST",
                self.api_url(
                    "/upload/drive/v3/files?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                ),
            )
        };

        let client = self.get_client();
        let mut refreshed_auth = false;
        for attempt in 0..TRANSFER_MAX_RETRIES {
            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                bail!("任务已取消");
            }
            if self
                .acquire_rate_slot_for_controlled(acc, abort_ctx)
                .await
                .is_err()
            {
                bail!("任务已取消");
            }
            let token = match self
                .get_access_token_controlled(acc, false, abort_ctx)
                .await?
            {
                ControlledTokenOutcome::Token(tok) => tok,
                ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
            };
            let req = if spec.existing_file_id.is_some() {
                client.patch(&url)
            } else {
                client.post(&url)
            };

            let req_fut = req
                .bearer_auth(&token)
                .header("Content-Type", &content_type)
                .body(body.clone())
                .send();
            let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    _ = ctx.wait_aborted() => bail!("任务已取消"),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };
            let resp = match send_res {
                Ok(r) => r,
                Err(e) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(method_label, "network");
                        if self
                            .sleep_retry_backoff(self.transfer_backoff_duration(attempt), abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    return Err(anyhow::Error::new(e)
                        .context(format!("上传元数据文件 {} network error", spec.file_name)));
                }
            };

            let status = resp.status();
            let retry_after = self.parse_retry_after_headers(resp.headers());
            let bytes = match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx)
                .await
            {
                Ok(b) => b,
                Err(BoundedBodyError::Aborted(_)) => bail!("任务已取消"),
                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                    bail!(
                        "上传元数据文件 {} 响应异常: {}",
                        spec.file_name,
                        BoundedBodyError::format_too_large(max_bytes, actual)
                    );
                }
                Err(BoundedBodyError::Transport(e)) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(method_label, "network");
                        if self
                            .sleep_retry_backoff(self.transfer_backoff_duration(attempt), abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    return Err(anyhow::Error::new(e)
                        .context(format!("上传元数据文件 {} network error", spec.file_name)));
                }
            };
            let txt = String::from_utf8_lossy(&bytes);
            if status.is_success() {
                let val: serde_json::Value = serde_json::from_slice(&bytes)?;
                return Self::parse_file_json(&val, spec.drive_id)
                    .ok_or_else(|| anyhow!("解析已上传的元数据节点信息失败"));
            }
            if status == reqwest::StatusCode::UNAUTHORIZED
                && !refreshed_auth
                && attempt + 1 < TRANSFER_MAX_RETRIES
            {
                refreshed_auth = true;
                crate::metrics::record_gdrive_retry(method_label, "401");
                match self.get_access_token_controlled(acc, true, abort_ctx).await {
                    Ok(ControlledTokenOutcome::Token(_)) => continue,
                    Ok(ControlledTokenOutcome::Aborted(_)) => bail!("任务已取消"),
                    Err(refresh_err) => {
                        tracing::warn!(
                            account_id = %acc.id,
                            drive_id = %spec.drive_id,
                            file_name = %spec.file_name,
                            error = %refresh_err,
                            "Token refresh failed after HTTP 401 during upload_metadata_file"
                        );
                        if matches!(
                            Self::classify_error(&format!("{:#}", refresh_err)),
                            PoolErrorKind::AuthDead
                                | PoolErrorKind::RateLimited
                                | PoolErrorKind::Transient
                        ) {
                            return Err(refresh_err);
                        }
                    }
                }
            }
            let is_retryable = is_retryable_transfer_status(status, &txt);
            if is_retryable
                && (status == reqwest::StatusCode::TOO_MANY_REQUESTS
                    || status == reqwest::StatusCode::FORBIDDEN)
            {
                if let Some(ra) = retry_after {
                    self.apply_retry_after_cooldown(&acc.id, ra);
                }
            }
            if is_retryable && attempt + 1 < TRANSFER_MAX_RETRIES {
                let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    "429"
                } else if status == reqwest::StatusCode::FORBIDDEN {
                    "403_rate_limit"
                } else {
                    "5xx"
                };
                crate::metrics::record_gdrive_retry(method_label, reason);
                let local_dur = self.transfer_backoff_duration(attempt);
                let dur = Self::compute_rate_limit_delay(local_dur, retry_after);
                if self.sleep_retry_backoff(dur, abort_ctx).await.is_some() {
                    bail!("任务已取消");
                }
                continue;
            }
            tracing::warn!(
                drive_id = %spec.drive_id,
                file_name = %spec.file_name,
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
        bail!(
            "上传元数据文件失败 ({}): max retries exceeded",
            spec.file_name
        )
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
        let url = self.drive_v3_url(&format!("/files/{}", file_id));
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
        for page_idx in 0..20 {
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
            if page_idx + 1 < 20 {
                self.sleep_list_delay(None).await;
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

    pub(in crate::gdrive) fn parse_file_json(
        f: &serde_json::Value,
        drive_id: &str,
    ) -> Option<CloudNode> {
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
                let kind = Self::classify_drive_scoped_error(&msg);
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
