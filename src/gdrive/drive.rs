use super::{GoogleDriveHub, PoolErrorKind};
use crate::models::{AccountDriveRole, CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

pub const RESUMABLE_UPLOAD_CHUNK_SIZE: usize = 8 * 1024 * 1024;
const TRANSFER_MAX_RETRIES: u32 = 4;
const RESUMABLE_CHUNK_MAX_RETRIES: u32 = 5;
const RESUMABLE_MAX_STALL_RETRIES: u32 = 3;

fn remove_part_file_with_retry(path: &Path) {
    // On Windows, if a task is aborted while `tokio::fs::File::write_all` is
    // still finishing on the blocking pool, an immediate unlink can hit
    // ERROR_SHARING_VIOLATION. Retry briefly off the Tokio worker thread until
    // the file handle is released.
    for attempt in 0..10u32 {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 9 => {
                let delay_ms = (5u64 << attempt.min(5)).min(50);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(_) => return,
        }
    }
}

struct PartFileGuard {
    path: Option<PathBuf>,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || remove_part_file_with_retry(&p));
            } else {
                remove_part_file_with_retry(&p);
            }
        }
    }
}

fn is_retryable_transfer_status(status: reqwest::StatusCode, err_text: &str) -> bool {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return true;
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        let low = err_text.to_ascii_lowercase();
        if (low.contains("ratelimitexceeded") || low.contains("userratelimitexceeded"))
            && !low.contains("downloadquotaexceeded")
            && !low.contains("dailylimitexceeded")
        {
            return true;
        }
    }
    false
}

enum ResumableQueryOutcome {
    Completed(CloudNode),
    CommittedOffset(u64),
    SessionGone(String),
    TransientError,
}

fn parse_resumable_range_next_offset(range_header: &str) -> Option<u64> {
    let trimmed = range_header.trim();
    let rest = trimmed.strip_prefix("bytes=")?;
    let (_, end_str) = rest.split_once('-')?;
    let end = end_str.trim().parse::<u64>().ok()?;
    end.checked_add(1)
}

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

    fn transfer_backoff_duration(&self, attempt: u32) -> std::time::Duration {
        let jitter = rand::Rng::gen_range(&mut rand::thread_rng(), 150..650);
        let default_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
        self.compute_backoff_duration(default_ms)
    }

    async fn query_resumable_upload_offset(
        client: &reqwest::Client,
        session_uri: &str,
        token: &str,
        total_size: u64,
        drive_id: &str,
    ) -> ResumableQueryOutcome {
        let resp = match client
            .put(session_uri)
            .bearer_auth(token)
            .header("Content-Length", "0")
            .header("Content-Range", format!("bytes */{}", total_size))
            .body(Vec::<u8>::new())
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return ResumableQueryOutcome::TransientError,
        };
        let status = resp.status();
        if status.as_u16() == 308 {
            let committed = resp
                .headers()
                .get(reqwest::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_resumable_range_next_offset)
                .unwrap_or(0)
                .min(total_size);
            return ResumableQueryOutcome::CommittedOffset(committed);
        }
        if status.is_success() {
            if let Ok(txt) = resp.text().await {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if let Some(node) = Self::parse_file_json(&val, drive_id) {
                        return ResumableQueryOutcome::Completed(node);
                    }
                }
            }
            return ResumableQueryOutcome::TransientError;
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            let txt = resp.text().await.unwrap_or_default();
            return ResumableQueryOutcome::SessionGone(format!(
                "Resumable upload session expired or gone ({}): {}",
                status, txt
            ));
        }
        ResumableQueryOutcome::TransientError
    }

    pub async fn download_file_stream(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        let url = self.drive_v3_url(&format!("/files/{}", file_id));
        self.download_file_stream_from_url(acc, &url, file_id).await
    }

    pub(super) async fn download_file_stream_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_from_url_with_range(acc, url, file_id, None)
            .await
    }

    async fn download_file_stream_from_url_with_range(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        range_start: Option<u64>,
    ) -> Result<reqwest::Response> {
        let client = self.get_transfer_client();
        let mut refreshed_auth = false;
        for attempt in 0..TRANSFER_MAX_RETRIES {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let mut req = client
                .get(url)
                .bearer_auth(&token)
                .query(&[("alt", "media"), ("supportsAllDrives", "true")]);
            if let Some(start) = range_start.filter(|&s| s > 0) {
                req = req.header(reqwest::header::RANGE, format!("bytes={}-", start));
            }
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return Ok(resp);
                    }
                    let txt = resp.text().await.unwrap_or_default();
                    if status == reqwest::StatusCode::UNAUTHORIZED
                        && !refreshed_auth
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("GET", "401");
                        self.get_access_token(acc, true).await?;
                        continue;
                    }
                    if is_retryable_transfer_status(status, &txt)
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            "429"
                        } else if status == reqwest::StatusCode::FORBIDDEN {
                            "403_rate_limit"
                        } else {
                            "5xx"
                        };
                        crate::metrics::record_gdrive_retry("GET", reason);
                        tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                        continue;
                    }
                    bail!("Download file {} failed ({}): {}", file_id, status, txt);
                }
                Err(e) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry("GET", "network");
                        tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                        continue;
                    }
                    return Err(anyhow::Error::new(e)
                        .context(format!("Download file {} network error", file_id)));
                }
            }
        }
        bail!("Download file {} max retries exceeded", file_id)
    }

    pub async fn download_file_to_path(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        let url = self.drive_v3_url(&format!("/files/{}", file_id));
        self.download_file_to_path_from_url(acc, &url, file_id, target)
            .await
    }

    pub(super) async fn download_file_to_path_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        let initial_resp = self
            .download_file_stream_from_url_with_range(acc, url, file_id, None)
            .await?;
        let mut expected_len: Option<u64> =
            if initial_resp.status() == reqwest::StatusCode::OK {
                initial_resp.content_length()
            } else {
                None
            };

        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        tokio::fs::create_dir_all(parent).await?;

        let base_name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "download".to_string());
        let part_path = parent.join(format!(
            ".{}.{}.part",
            base_name,
            uuid::Uuid::new_v4().simple()
        ));
        let mut guard = PartFileGuard::new(part_path.clone());

        let write_result: Result<u64> = async {
            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut total_bytes: u64 = 0;
            let mut current_resp = initial_resp;

            for stream_attempt in 0..TRANSFER_MAX_RETRIES {
                let mut stream = current_resp.bytes_stream();
                let mut stream_err: Option<anyhow::Error> = None;

                while let Some(chunk_res) = stream.next().await {
                    match chunk_res {
                        Ok(chunk) => {
                            file.write_all(&chunk).await?;
                            total_bytes += chunk.len() as u64;
                        }
                        Err(e) => {
                            stream_err = Some(anyhow::Error::new(e).context(format!(
                                "Streaming download interrupted for file {}",
                                file_id
                            )));
                            break;
                        }
                    }
                }

                if stream_err.is_none() {
                    if let Some(expected) = expected_len {
                        if total_bytes != expected {
                            stream_err = Some(anyhow!(
                                "Streaming download incomplete for file {}: received {} of {} bytes (unexpected eof)",
                                file_id,
                                total_bytes,
                                expected
                            ));
                        }
                    }
                }

                if let Some(err) = stream_err {
                    if stream_attempt + 1 >= TRANSFER_MAX_RETRIES {
                        return Err(err);
                    }
                    let _ = file.flush().await;
                    crate::metrics::record_gdrive_retry("GET", "stream_resume");
                    tokio::time::sleep(self.transfer_backoff_duration(stream_attempt)).await;

                    let range_start = (total_bytes > 0).then_some(total_bytes);
                    match self
                        .download_file_stream_from_url_with_range(acc, url, file_id, range_start)
                        .await
                    {
                        Ok(next_resp) => {
                            if next_resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                                file.set_len(0).await?;
                                file.seek(SeekFrom::Start(0)).await?;
                                total_bytes = 0;
                                expected_len = next_resp.content_length();
                            }
                            current_resp = next_resp;
                            continue;
                        }
                        Err(retry_err) => {
                            if range_start.is_some()
                                && retry_err.to_string().contains("(416")
                            {
                                file.set_len(0).await?;
                                file.seek(SeekFrom::Start(0)).await?;
                                total_bytes = 0;
                                let fresh_resp = self
                                    .download_file_stream_from_url_with_range(
                                        acc, url, file_id, None,
                                    )
                                    .await?;
                                expected_len = fresh_resp.content_length();
                                current_resp = fresh_resp;
                                continue;
                            }
                            return Err(retry_err);
                        }
                    }
                }

                file.flush().await?;
                drop(file);
                tokio::fs::rename(&part_path, target).await?;
                return Ok(total_bytes);
            }

            bail!("Streaming download interrupted for file {}: max retries exceeded", file_id)
        }
        .await;

        match write_result {
            Ok(total_bytes) => {
                guard.disarm();
                Ok(total_bytes)
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                guard.disarm();
                Err(e)
            }
        }
    }

    /// Streams a local file to Google Drive via `uploadType=resumable` in fixed 8 MB chunks.
    /// Strictly guarded by `account.read_only_lock`.
    #[allow(clippy::too_many_arguments)]
    pub async fn upload_file_resumable(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        source_path: &Path,
    ) -> Result<CloudNode> {
        let init_url = if let Some(fid) = existing_file_id {
            self.api_url(&format!(
                "/upload/drive/v3/files/{}?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                fid
            ))
        } else {
            self.api_url(
                "/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
            )
        };
        self.upload_file_resumable_to_url(
            acc,
            &init_url,
            drive_id,
            parent_id,
            existing_file_id,
            file_name,
            source_path,
            RESUMABLE_UPLOAD_CHUNK_SIZE,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn upload_file_resumable_to_url(
        &self,
        acc: &GoogleAccount,
        init_url: &str,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        source_path: &Path,
        chunk_size: usize,
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "Account '{}' has Read-Only Lock enabled! Disable read_only_lock to upload files to Google Drive.",
                acc.name
            );
        }

        let mut file = tokio::fs::File::open(source_path)
            .await
            .with_context(|| format!("Failed to open local file '{}'", source_path.display()))?;
        let total_size = file.metadata().await?.len();
        let mime = mime_guess::from_path(file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let client = self.get_transfer_client();
        let meta_json = if existing_file_id.is_some() {
            json!({ "name": file_name })
        } else {
            json!({ "name": file_name, "parents": [parent_id] })
        };
        let init_method_label = if existing_file_id.is_some() {
            "PATCH"
        } else {
            "POST"
        };

        let mut token = self.get_access_token(acc, false).await?;
        let mut init_refreshed_auth = false;
        let mut session_uri_opt: Option<String> = None;

        for attempt in 0..TRANSFER_MAX_RETRIES {
            self.acquire_rate_slot_for(acc).await;
            let init_req = if existing_file_id.is_some() {
                client.patch(init_url)
            } else {
                client.post(init_url)
            };
            match init_req
                .bearer_auth(&token)
                .header("Content-Type", "application/json; charset=UTF-8")
                .header("X-Upload-Content-Type", &mime)
                .header("X-Upload-Content-Length", total_size.to_string())
                .json(&meta_json)
                .send()
                .await
            {
                Ok(init_resp) => {
                    let init_status = init_resp.status();
                    if init_status.is_success() {
                        let raw_location = init_resp
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                anyhow!("Resumable upload initiation missing Location header")
                            })?
                            .to_string();
                        let resolved = url::Url::parse(init_url)
                            .and_then(|base| base.join(&raw_location))
                            .map(|u| u.to_string())
                            .unwrap_or(raw_location);
                        session_uri_opt = Some(resolved);
                        break;
                    }
                    let txt = init_resp.text().await.unwrap_or_default();
                    if init_status == reqwest::StatusCode::UNAUTHORIZED
                        && !init_refreshed_auth
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        init_refreshed_auth = true;
                        crate::metrics::record_gdrive_retry(init_method_label, "401");
                        token = self.get_access_token(acc, true).await?;
                        continue;
                    }
                    if is_retryable_transfer_status(init_status, &txt)
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        let reason = if init_status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            "429"
                        } else if init_status == reqwest::StatusCode::FORBIDDEN {
                            "403_rate_limit"
                        } else {
                            "5xx"
                        };
                        crate::metrics::record_gdrive_retry(init_method_label, reason);
                        tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                        continue;
                    }
                    bail!(
                        "Resumable upload initiation failed ({}): {}",
                        init_status,
                        txt
                    );
                }
                Err(e) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(init_method_label, "network");
                        tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                        continue;
                    }
                    return Err(anyhow::Error::new(e)
                        .context("Resumable upload initiation network error"));
                }
            }
        }
        let session_uri = session_uri_opt
            .ok_or_else(|| anyhow!("Resumable upload initiation max retries exceeded"))?;

        if total_size == 0 {
            let mut empty_refreshed_auth = false;
            for attempt in 0..RESUMABLE_CHUNK_MAX_RETRIES {
                match client
                    .put(&session_uri)
                    .bearer_auth(&token)
                    .header("Content-Type", &mime)
                    .header("Content-Length", "0")
                    .header("Content-Range", "bytes */0")
                    .body(Vec::<u8>::new())
                    .send()
                    .await
                {
                    Ok(resp) => {
                        let status = resp.status();
                        let txt = resp.text().await.unwrap_or_default();
                        if status.is_success() {
                            let val: serde_json::Value = serde_json::from_str(&txt)?;
                            return Self::parse_file_json(&val, drive_id)
                                .ok_or_else(|| anyhow!("Failed to parse uploaded file node"));
                        }
                        if status == reqwest::StatusCode::UNAUTHORIZED
                            && !empty_refreshed_auth
                            && attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                        {
                            empty_refreshed_auth = true;
                            crate::metrics::record_gdrive_retry("PUT", "401");
                            token = self.get_access_token(acc, true).await?;
                            continue;
                        }
                        if is_retryable_transfer_status(status, &txt)
                            && attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                        {
                            crate::metrics::record_gdrive_retry("PUT", "empty_retry");
                            tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                            continue;
                        }
                        bail!("Resumable empty file upload failed ({}): {}", status, txt);
                    }
                    Err(e) => {
                        if attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                            crate::metrics::record_gdrive_retry("PUT", "network");
                            tokio::time::sleep(self.transfer_backoff_duration(attempt)).await;
                            continue;
                        }
                        return Err(anyhow::Error::new(e)
                            .context("Resumable empty file upload network error"));
                    }
                }
            }
            bail!("Resumable empty file upload max retries exceeded");
        }

        let eff_chunk = chunk_size.max(1);
        let mut offset: u64 = 0;
        let mut stall_count: u32 = 0;
        while offset < total_size {
            let to_read = (total_size - offset).min(eff_chunk as u64) as usize;
            let mut chunk = vec![0u8; to_read];
            let mut filled = 0usize;
            while filled < to_read {
                let n = file.read(&mut chunk[filled..]).await?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 {
                bail!(
                    "Unexpected EOF while reading '{}' at offset {}/{}",
                    source_path.display(),
                    offset,
                    total_size
                );
            }
            chunk.truncate(filled);
            let chunk_bytes = axum::body::Bytes::from(chunk);

            let end = offset + filled as u64 - 1;
            let content_range = format!("bytes {}-{}/{}", offset, end, total_size);
            let mut chunk_refreshed_auth = false;
            let mut chunk_progressed = false;

            for chunk_attempt in 0..RESUMABLE_CHUNK_MAX_RETRIES {
                let send_res = client
                    .put(&session_uri)
                    .bearer_auth(&token)
                    .header("Content-Type", &mime)
                    .header("Content-Range", &content_range)
                    .body(chunk_bytes.clone())
                    .send()
                    .await;

                match send_res {
                    Ok(resp) => {
                        let status = resp.status();
                        if status.as_u16() == 308 {
                            // Per Google Drive resumable upload protocol, a 308 without a
                            // Range header indicates 0 bytes have been committed so far.
                            let next_offset = resp
                                .headers()
                                .get(reqwest::header::RANGE)
                                .and_then(|v| v.to_str().ok())
                                .and_then(parse_resumable_range_next_offset)
                                .unwrap_or(0);
                            if next_offset > total_size {
                                bail!(
                                    "Resumable upload server reported out-of-bounds offset {} > {}",
                                    next_offset,
                                    total_size
                                );
                            }
                            if next_offset <= offset {
                                stall_count += 1;
                                if stall_count > RESUMABLE_MAX_STALL_RETRIES {
                                    bail!(
                                        "Resumable upload stalled at offset {}/{} (server committed {})",
                                        offset,
                                        total_size,
                                        next_offset
                                    );
                                }
                                tokio::time::sleep(self.transfer_backoff_duration(stall_count - 1))
                                    .await;
                            } else {
                                stall_count = 0;
                            }
                            if next_offset != offset + filled as u64 {
                                file.seek(SeekFrom::Start(next_offset)).await?;
                            }
                            offset = next_offset;
                            chunk_progressed = true;
                            break;
                        }
                        if status.is_success() {
                            let txt = resp.text().await?;
                            let val: serde_json::Value = serde_json::from_str(&txt)?;
                            return Self::parse_file_json(&val, drive_id)
                                .ok_or_else(|| anyhow!("Failed to parse uploaded file node"));
                        }
                        let txt = resp.text().await.unwrap_or_default();
                        if status == reqwest::StatusCode::UNAUTHORIZED
                            && !chunk_refreshed_auth
                            && chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                        {
                            chunk_refreshed_auth = true;
                            crate::metrics::record_gdrive_retry("PUT", "401");
                            token = self.get_access_token(acc, true).await?;
                            continue;
                        }
                        if is_retryable_transfer_status(status, &txt)
                            && chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                        {
                            let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                                "429"
                            } else if status == reqwest::StatusCode::FORBIDDEN {
                                "403_rate_limit"
                            } else {
                                "5xx"
                            };
                            crate::metrics::record_gdrive_retry("PUT", reason);
                            tokio::time::sleep(self.transfer_backoff_duration(chunk_attempt)).await;
                            match Self::query_resumable_upload_offset(
                                &client,
                                &session_uri,
                                &token,
                                total_size,
                                drive_id,
                            )
                            .await
                            {
                                ResumableQueryOutcome::Completed(node) => return Ok(node),
                                ResumableQueryOutcome::CommittedOffset(committed) => {
                                    if committed > offset {
                                        stall_count = 0;
                                        file.seek(SeekFrom::Start(committed)).await?;
                                        offset = committed;
                                        chunk_progressed = true;
                                        break;
                                    } else if committed < offset {
                                        stall_count += 1;
                                        if stall_count > RESUMABLE_MAX_STALL_RETRIES {
                                            bail!(
                                                "Resumable upload stalled at offset {}/{} (server rolled back to {})",
                                                offset,
                                                total_size,
                                                committed
                                            );
                                        }
                                        file.seek(SeekFrom::Start(committed)).await?;
                                        offset = committed;
                                        chunk_progressed = true;
                                        break;
                                    }
                                    continue;
                                }
                                ResumableQueryOutcome::SessionGone(msg) => bail!("{}", msg),
                                ResumableQueryOutcome::TransientError => continue,
                            }
                        }
                        bail!(
                            "Resumable upload chunk ({}) failed ({}): {}",
                            content_range,
                            status,
                            txt
                        );
                    }
                    Err(e) => {
                        if chunk_attempt + 1 >= RESUMABLE_CHUNK_MAX_RETRIES {
                            return Err(anyhow::Error::new(e).context(format!(
                                "Resumable upload chunk ({}) network error",
                                content_range
                            )));
                        }
                        crate::metrics::record_gdrive_retry("PUT", "network");
                        tokio::time::sleep(self.transfer_backoff_duration(chunk_attempt)).await;
                        match Self::query_resumable_upload_offset(
                            &client,
                            &session_uri,
                            &token,
                            total_size,
                            drive_id,
                        )
                        .await
                        {
                            ResumableQueryOutcome::Completed(node) => return Ok(node),
                            ResumableQueryOutcome::CommittedOffset(committed) => {
                                if committed > offset {
                                    stall_count = 0;
                                    file.seek(SeekFrom::Start(committed)).await?;
                                    offset = committed;
                                    chunk_progressed = true;
                                    break;
                                } else if committed < offset {
                                    stall_count += 1;
                                    if stall_count > RESUMABLE_MAX_STALL_RETRIES {
                                        bail!(
                                            "Resumable upload stalled at offset {}/{} (server rolled back to {})",
                                            offset,
                                            total_size,
                                            committed
                                        );
                                    }
                                    file.seek(SeekFrom::Start(committed)).await?;
                                    offset = committed;
                                    chunk_progressed = true;
                                    break;
                                }
                                continue;
                            }
                            ResumableQueryOutcome::SessionGone(msg) => bail!("{}", msg),
                            ResumableQueryOutcome::TransientError => continue,
                        }
                    }
                }
            }
            if !chunk_progressed {
                bail!(
                    "Resumable upload chunk ({}) max retries exceeded",
                    content_range
                );
            }
        }

        bail!("Resumable upload ended without completion response")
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
