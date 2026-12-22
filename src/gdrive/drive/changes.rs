use super::super::http::RetryResponseMode;
use super::GdriveDriveClient;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt;
use std::time::Duration;

#[derive(Debug)]
struct WatchRegisterHttpError {
    status: u16,
    is_rate_limit: bool,
    retry_after: Option<Duration>,
    summary: Option<String>,
}

impl fmt::Display for WatchRegisterHttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.summary {
            Some(summary) => write!(
                f,
                "注册 Google Push 通知通道失败 (HTTP {})：{}",
                self.status, summary
            ),
            None => write!(f, "注册 Google Push 通知通道失败 (HTTP {})", self.status),
        }
    }
}

impl std::error::Error for WatchRegisterHttpError {}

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

#[derive(Clone, Copy)]
struct WatchChannelRequest<'a> {
    drive_id: &'a str,
    is_team_drive: bool,
    page_token: &'a str,
    callback_url: &'a str,
    channel_token: &'a str,
}

#[derive(Clone, Copy)]
struct WatchRetryPolicy {
    max_attempts: u32,
    retry_transient: bool,
    max_retry_delay: Option<Duration>,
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

pub fn watch_register_http_error(err: &anyhow::Error) -> Option<(u16, bool, Option<Duration>)> {
    err.downcast_ref::<WatchRegisterHttpError>()
        .map(|e| (e.status, e.is_rate_limit, e.retry_after))
}

fn parse_watch_registration(
    val: &serde_json::Value,
    channel_id: String,
    default_exp_ms: i64,
) -> Result<WatchRegistration> {
    let res_id = val
        .get("resourceId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("Google Drive Push 通知通道注册响应缺少有效 resourceId"))?
        .to_string();
    let final_exp = val
        .get("expiration")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(default_exp_ms);
    Ok(WatchRegistration {
        channel_id,
        resource_id: res_id,
        expiration_ms: final_exp,
    })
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
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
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
                Ok(super::parse_file_json(&val, drive_id))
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

            let changes_url = self.inner.drive_v3_url("/changes");
            let val = self
                .inner
                .get_json_with_retry(acc, &changes_url, &q)
                .await?;
            pages += 1;
            if let Some(arr) = val.get("changes").and_then(|v| v.as_array()) {
                for ch in arr {
                    let Some(fid) = ch.get("fileId").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let removed_flag = ch.get("removed").and_then(|v| v.as_bool()).unwrap_or(false);
                    let file_obj = ch.get("file");
                    if !should_include_change_for_drive(drive_id, is_team_drive, file_obj) {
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
                        if let Some(node) = super::parse_file_json(f, drive_id) {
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
                    self.inner.sleep_list_delay(None).await;
                    continue;
                }
            }
            break;
        }
        Ok((new_start_token, changes))
    }

    async fn register_watch_channel_inner(
        &self,
        acc: &GoogleAccount,
        req: WatchChannelRequest<'_>,
        retry: WatchRetryPolicy,
    ) -> Result<WatchRegistration> {
        let mut q = vec![
            ("pageToken", req.page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if req.is_team_drive && req.drive_id != "root" {
            q.push(("driveId", req.drive_id.to_string()));
        }

        let watch_url = self.inner.api_url("/drive/v3/changes/watch");
        let mut channel_id = String::new();
        let mut exp_ms = 0i64;
        let mut build_body = || {
            channel_id = uuid::Uuid::new_v4().to_string();
            exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;
            json!({
                "id": channel_id,
                "type": "web_hook",
                "address": req.callback_url,
                "token": req.channel_token,
                "expiration": exp_ms,
            })
        };
        let val = self
            .inner
            .post_json_unrestricted_with_retry(
                acc,
                &watch_url,
                &q,
                crate::gdrive::http::RetryJsonBody::PerAttempt(&mut build_body),
                crate::gdrive::http::UnrestrictedPostOptions {
                    max_attempts: retry.max_attempts,
                    retry_transient: retry.retry_transient,
                    max_retry_delay: retry.max_retry_delay,
                    response_mode: RetryResponseMode::StrictJsonOkNoBodyRetry,
                    exhaust_label: "Google Drive Watch",
                    abort_ctx: None,
                },
            )
            .await?;
        parse_watch_registration(&val, channel_id, exp_ms)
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
        self.register_watch_channel_inner(
            acc,
            WatchChannelRequest {
                drive_id,
                is_team_drive,
                page_token,
                callback_url,
                channel_token,
            },
            WatchRetryPolicy {
                max_attempts: 4,
                retry_transient: true,
                max_retry_delay: Some(Duration::from_secs(5)),
            },
        )
        .await
    }

    /// Interactive-safe watch registration: at most one forced 401 token refresh,
    /// without retrying transient 429/5xx/network errors on user-facing HTTP routes.
    pub async fn register_watch_channel_interactive(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        self.register_watch_channel_inner(
            acc,
            WatchChannelRequest {
                drive_id,
                is_team_drive,
                page_token,
                callback_url,
                channel_token,
            },
            WatchRetryPolicy {
                max_attempts: 2,
                retry_transient: false,
                max_retry_delay: None,
            },
        )
        .await
    }

    /// Single-attempt watch registration with 401 refresh and typed `WatchRegisterHttpError`
    /// classification for scheduled background renewal backoff and terminal suppression.
    pub(crate) async fn register_watch_channel_for_scheduler(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        let mut q = vec![
            ("pageToken", page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }

        let watch_url = self.inner.api_url("/drive/v3/changes/watch");
        let mut attempt = 0u8;
        loop {
            self.inner.acquire_rate_slot_for(acc).await;
            let token = self.inner.auth().get_access_token(acc, attempt > 0).await?;
            let channel_id = uuid::Uuid::new_v4().to_string();
            let exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;

            let resp = self
                .inner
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
            if status == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                crate::metrics::record_gdrive_retry("POST", "401");
                let _ = resp.text().await;
                attempt += 1;
                continue;
            }

            let parsed_retry_after = if status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
                || status == reqwest::StatusCode::FORBIDDEN
            {
                self.inner.parse_retry_after_headers(resp.headers())
            } else {
                None
            };
            let body = resp.text().await?;
            if !status.is_success() {
                let is_rate_limit = status == reqwest::StatusCode::TOO_MANY_REQUESTS
                    || (status == reqwest::StatusCode::FORBIDDEN
                        && (body.contains("rateLimitExceeded")
                            || body.contains("userRateLimitExceeded")));
                let retry_after =
                    if status == reqwest::StatusCode::SERVICE_UNAVAILABLE || is_rate_limit {
                        parsed_retry_after
                    } else {
                        None
                    };
                if is_rate_limit {
                    if let Some(ra) = retry_after {
                        self.inner.apply_retry_after_cooldown(&acc.id, ra);
                    }
                }
                tracing::warn!(
                    drive_id = %drive_id,
                    status = status.as_u16(),
                    is_rate_limit,
                    retry_after_secs = retry_after.map(|d| d.as_secs()),
                    body_snippet = %crate::outbound::truncate_body_for_log(&body, 512),
                    "Changes.Watch registration returned non-success status"
                );
                let summary = super::super::http::extract_google_api_error_summary(&body);
                return Err(anyhow::Error::new(WatchRegisterHttpError {
                    status: status.as_u16(),
                    is_rate_limit,
                    retry_after,
                    summary,
                }));
            }
            let val: serde_json::Value = serde_json::from_str(&body)?;
            return parse_watch_registration(&val, channel_id, exp_ms);
        }
    }

    async fn stop_watch_channel_inner(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
        max_attempts: u32,
        retry_transient: bool,
        max_retry_delay: Option<Duration>,
    ) -> Result<()> {
        if channel_id.is_empty() || resource_id.is_empty() {
            return Ok(());
        }
        let stop_url = self.inner.api_url("/drive/v3/channels/stop");
        let body = json!({
            "id": channel_id,
            "resourceId": resource_id,
        });
        self.inner
            .post_json_unrestricted_with_retry(
                acc,
                &stop_url,
                &[],
                crate::gdrive::http::RetryJsonBody::Static(&body),
                crate::gdrive::http::UnrestrictedPostOptions {
                    max_attempts,
                    retry_transient,
                    max_retry_delay,
                    response_mode: RetryResponseMode::EmptyOrNotFoundSuccess,
                    exhaust_label: "Google Drive Watch Stop",
                    abort_ctx: None,
                },
            )
            .await?;
        Ok(())
    }

    pub async fn stop_watch_channel(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        self.stop_watch_channel_inner(
            acc,
            channel_id,
            resource_id,
            3,
            true,
            Some(Duration::from_secs(5)),
        )
        .await
    }

    /// Interactive-safe watch channel stop: at most one forced 401 token refresh,
    /// without retrying transient 429/5xx/network errors on user-facing HTTP routes.
    pub async fn stop_watch_channel_interactive(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        self.stop_watch_channel_inner(acc, channel_id, resource_id, 2, false, None)
            .await
    }
}
