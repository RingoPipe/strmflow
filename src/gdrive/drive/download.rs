use super::super::http::{read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES};
use super::super::{ControlledTokenOutcome, GoogleDriveHub, PoolErrorKind, RequestAbortCtx};
use super::{is_retryable_transfer_status, TRANSFER_MAX_RETRIES};
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use crate::path_utils::{compact_temp_token, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use futures::StreamExt;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};

/// Hard safety ceiling for in-memory `download_file_bytes` calls (64 MiB).
/// Any larger file must stream directly to disk via `download_file_to_path`.
pub const MAX_DOWNLOAD_FILE_BYTES: usize = 64 * 1024 * 1024;
const STREAM_FILE_WRITE_BUF_BYTES: usize = 64 * 1024;

/// Controls inner HTTP retry, backoff sleep, and mid-stream resume limits for
/// streaming Google Drive downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gdrive) struct StreamDownloadRetryPolicy {
    pub max_http_attempts: u32,
    pub sleep_on_retry: bool,
    pub max_stream_attempts: u32,
}

impl StreamDownloadRetryPolicy {
    /// Full single-account retry policy used for direct callers and 1-account pools.
    pub const fn full() -> Self {
        Self {
            max_http_attempts: TRANSFER_MAX_RETRIES,
            sleep_on_retry: true,
            max_stream_attempts: TRANSFER_MAX_RETRIES,
        }
    }

    /// Fail-fast policy for multi-account pooled streaming calls: stop after 1 HTTP
    /// attempt on retryable errors with zero inner sleep and cap mid-stream resume
    /// so inner retries cannot multiply before `execute_pooled` rotates accounts.
    pub const fn fail_fast() -> Self {
        Self {
            max_http_attempts: 1,
            sleep_on_retry: false,
            max_stream_attempts: 2,
        }
    }

    /// Selects fail-fast when the pool has backup accounts, otherwise preserves full retries.
    pub const fn for_pool_size(candidate_count: usize) -> Self {
        if candidate_count > 1 {
            Self::fail_fast()
        } else {
            Self::full()
        }
    }
}

async fn reset_part_writer(writer: &mut BufWriter<tokio::fs::File>) -> Result<()> {
    writer.flush().await?;
    writer.get_mut().set_len(0).await?;
    writer.seek(SeekFrom::Start(0)).await?;
    Ok(())
}

fn compact_download_part_name() -> String {
    format!(".sfd_{}.part", compact_temp_token())
}

fn remove_part_file_with_retry(path: &Path) {
    let io_path = to_windows_io_path(path);
    // On Windows, if a task is aborted while `tokio::fs::File::write_all` is
    // still finishing on the blocking pool, an immediate unlink can hit
    // ERROR_SHARING_VIOLATION. Retry briefly off the Tokio worker thread until
    // the file handle is released.
    for attempt in 0..10u32 {
        match std::fs::remove_file(io_path.as_ref()) {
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

#[derive(Clone, Copy)]
pub(in crate::gdrive) struct StreamDownloadOptions<'a> {
    pub range_header: Option<&'a str>,
    pub policy: StreamDownloadRetryPolicy,
    pub control: Option<&'a JobControl>,
}

impl GoogleDriveHub {
    pub async fn download_file_bytes(&self, acc: &GoogleAccount, file_id: &str) -> Result<Vec<u8>> {
        self.download_file_bytes_controlled(acc, file_id, None)
            .await
    }

    pub async fn download_file_bytes_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_with_limit_controlled(
            acc,
            file_id,
            MAX_DOWNLOAD_FILE_BYTES,
            control,
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_bytes_with_limit(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_with_limit_controlled(acc, file_id, max_bytes, None)
            .await
    }

    pub(in crate::gdrive) async fn download_file_bytes_with_limit_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        max_bytes: usize,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        let abort_ctx = control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let client = self.get_client();
        let file_url = self.drive_v3_url(&format!("/files/{}", file_id));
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
            let req_fut = client
                .get(&file_url)
                .bearer_auth(&token)
                .query(&[("alt", "media"), ("supportsAllDrives", "true")])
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
                        crate::metrics::record_gdrive_retry("GET", "network");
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
                        .context(format!("Download file {} network error", file_id)));
                }
            };

            let status = resp.status();
            if !status.is_success() {
                let retry_after = self.parse_retry_after_headers(resp.headers());
                let txt =
                    match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx)
                        .await
                    {
                        Ok(t) => t,
                        Err(_) => bail!("任务已取消"),
                    };
                if status == reqwest::StatusCode::UNAUTHORIZED
                    && !refreshed_auth
                    && attempt + 1 < TRANSFER_MAX_RETRIES
                {
                    refreshed_auth = true;
                    crate::metrics::record_gdrive_retry("GET", "401");
                    match self.get_access_token_controlled(acc, true, abort_ctx).await {
                        Ok(ControlledTokenOutcome::Token(_)) => continue,
                        Ok(ControlledTokenOutcome::Aborted(_)) => bail!("任务已取消"),
                        Err(refresh_err) => {
                            tracing::warn!(
                                account_id = %acc.id,
                                file_id = %file_id,
                                error = %refresh_err,
                                "Token refresh failed after HTTP 401 during download_file_bytes"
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
                    crate::metrics::record_gdrive_retry("GET", reason);
                    let local_dur = self.transfer_backoff_duration(attempt);
                    let dur = Self::compute_rate_limit_delay(local_dur, retry_after);
                    if self.sleep_retry_backoff(dur, abort_ctx).await.is_some() {
                        bail!("任务已取消");
                    }
                    continue;
                }
                tracing::warn!(
                    file_id = %file_id,
                    status = status.as_u16(),
                    body_snippet = %crate::outbound::truncate_body_for_log(&txt, 512),
                    "Google Drive file download returned non-success status"
                );
                match Self::extract_google_api_error_summary(&txt) {
                    Some(summary) => {
                        bail!("下载云端文件失败 (HTTP {})：{}", status.as_u16(), summary)
                    }
                    None => bail!("下载云端文件失败 (HTTP {})", status.as_u16()),
                }
            }

            if let Some(len) = resp.content_length() {
                if len > max_bytes as u64 {
                    crate::metrics::record_gdrive_download_size_limit_rejection("content_length");
                    tracing::warn!(
                        file_id = %file_id,
                        content_length = len,
                        max_bytes,
                        stage = "content_length",
                        "Rejected in-memory Google Drive download exceeding size ceiling"
                    );
                    bail!(
                        "文件体积 ({} 字节) 超过内存下载安全上限 ({} MiB)，请改用流式落盘下载",
                        len,
                        max_bytes / (1024 * 1024)
                    );
                }
            }
            let mut buf = Vec::with_capacity(
                resp.content_length()
                    .map(|n| (n as usize).min(max_bytes))
                    .unwrap_or(0),
            );
            let mut stream = resp.bytes_stream();
            let mut stream_err = None;
            loop {
                let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                    tokio::select! {
                        biased;
                        _ = ctx.wait_aborted() => bail!("任务已取消"),
                        chunk = stream.next() => chunk,
                    }
                } else {
                    stream.next().await
                };
                let Some(chunk) = next_chunk else {
                    break;
                };
                match chunk {
                    Ok(bytes) => {
                        let received_bytes = buf.len().saturating_add(bytes.len());
                        if received_bytes > max_bytes {
                            crate::metrics::record_gdrive_download_size_limit_rejection("stream");
                            tracing::warn!(
                                file_id = %file_id,
                                received_bytes,
                                max_bytes,
                                stage = "stream",
                                "Aborted in-memory Google Drive download exceeding size ceiling during stream"
                            );
                            bail!(
                                "文件下载体积超过内存安全上限 ({} MiB)，已中断以防止内存溢出",
                                max_bytes / (1024 * 1024)
                            );
                        }
                        buf.extend_from_slice(&bytes);
                    }
                    Err(e) => {
                        stream_err = Some(e);
                        break;
                    }
                }
            }
            if let Some(e) = stream_err {
                if attempt + 1 < TRANSFER_MAX_RETRIES {
                    crate::metrics::record_gdrive_retry("GET", "network");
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
                    .context(format!("Download file {} network error", file_id)));
            }
            return Ok(buf);
        }
        bail!("Download file {} max retries exceeded", file_id)
    }

    pub async fn download_file_stream(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_with_range_header(acc, file_id, None)
            .await
    }

    pub async fn download_file_stream_with_range_header(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_with_policy(
            acc,
            file_id,
            range_header,
            StreamDownloadRetryPolicy::full(),
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_stream_with_policy(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
        policy: StreamDownloadRetryPolicy,
    ) -> Result<reqwest::Response> {
        let url = self.drive_v3_url(&format!("/files/{}", file_id));
        self.download_file_stream_from_url_with_options(
            acc,
            &url,
            file_id,
            StreamDownloadOptions {
                range_header,
                policy,
                control: None,
            },
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_stream_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_from_url_with_options(
            acc,
            url,
            file_id,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control: None,
            },
        )
        .await
    }

    async fn download_file_stream_from_url_with_range(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        range_start: Option<u64>,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<reqwest::Response> {
        let raw = range_start
            .filter(|&s| s > 0)
            .map(|s| format!("bytes={}-", s));
        self.download_file_stream_from_url_with_options(
            acc,
            url,
            file_id,
            StreamDownloadOptions {
                range_header: raw.as_deref(),
                policy: opts.policy,
                control: opts.control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_stream_from_url_with_options(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<reqwest::Response> {
        let abort_ctx = opts.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let client = self.get_transfer_client();
        let max_attempts = opts.policy.max_http_attempts.max(1);
        let mut attempt = 0u32;
        let mut refreshed_auth = false;
        loop {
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
            let mut req = client
                .get(url)
                .bearer_auth(&token)
                .query(&[("alt", "media"), ("supportsAllDrives", "true")]);
            if let Some(r) = opts.range_header.map(str::trim).filter(|s| !s.is_empty()) {
                req = req.header(reqwest::header::RANGE, r);
            }
            let req_fut = req.send();
            let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    _ = ctx.wait_aborted() => bail!("任务已取消"),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };
            match send_res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return Ok(resp);
                    }
                    let retry_after = self.parse_retry_after_headers(resp.headers());
                    let txt =
                        match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx)
                            .await
                        {
                            Ok(t) => t,
                            Err(_) => bail!("任务已取消"),
                        };
                    let can_refresh_auth =
                        !refreshed_auth && (attempt == 0 || attempt + 1 < max_attempts);
                    if status == reqwest::StatusCode::UNAUTHORIZED && can_refresh_auth {
                        refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("GET", "401");
                        match self
                            .get_access_token_controlled(acc, true, abort_ctx)
                            .await?
                        {
                            ControlledTokenOutcome::Token(_) => {}
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        }
                        continue;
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
                    if is_retryable && attempt + 1 < max_attempts {
                        let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            "429"
                        } else if status == reqwest::StatusCode::FORBIDDEN {
                            "403_rate_limit"
                        } else {
                            "5xx"
                        };
                        crate::metrics::record_gdrive_retry("GET", reason);
                        if opts.policy.sleep_on_retry {
                            let local_dur = self.transfer_backoff_duration(attempt);
                            let dur = Self::compute_rate_limit_delay(local_dur, retry_after);
                            if self.sleep_retry_backoff(dur, abort_ctx).await.is_some() {
                                bail!("任务已取消");
                            }
                        }
                        attempt += 1;
                        continue;
                    }
                    bail!("Download file {} failed ({}): {}", file_id, status, txt);
                }
                Err(e) => {
                    if attempt + 1 < max_attempts {
                        crate::metrics::record_gdrive_retry("GET", "network");
                        if opts.policy.sleep_on_retry
                            && self
                                .sleep_retry_backoff(
                                    self.transfer_backoff_duration(attempt),
                                    abort_ctx,
                                )
                                .await
                                .is_some()
                        {
                            bail!("任务已取消");
                        }
                        attempt += 1;
                        continue;
                    }
                    return Err(anyhow::Error::new(e)
                        .context(format!("Download file {} network error", file_id)));
                }
            }
        }
    }

    pub async fn download_file_to_path(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_controlled(acc, file_id, target, None)
            .await
    }

    pub async fn download_file_to_path_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        control: Option<&JobControl>,
    ) -> Result<u64> {
        self.download_file_to_path_with_options(
            acc,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_with_options(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let url = self.drive_v3_url(&format!("/files/{}", file_id));
        self.download_file_to_path_from_url_with_options(acc, &url, file_id, target, opts)
            .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_to_path_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_from_url_with_options(
            acc,
            url,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control: None,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_from_url_with_options(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let abort_ctx = opts.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let initial_resp = self
            .download_file_stream_from_url_with_range(acc, url, file_id, None, opts)
            .await?;
        let mut expected_len: Option<u64> = if initial_resp.status() == reqwest::StatusCode::OK {
            initial_resp.content_length()
        } else {
            None
        };

        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;

        let part_path = parent.join(compact_download_part_name());
        let io_part_path = to_windows_io_path(&part_path).into_owned();
        let io_target = to_windows_io_path(target).into_owned();
        let mut guard = PartFileGuard::new(part_path.clone());

        let max_stream_attempts = opts.policy.max_stream_attempts.max(1);
        let write_result: Result<u64> = async {
            let file = tokio::fs::File::create(&io_part_path).await?;
            let mut writer = BufWriter::with_capacity(STREAM_FILE_WRITE_BUF_BYTES, file);
            let mut total_bytes: u64 = 0;
            let mut current_resp = initial_resp;

            for stream_attempt in 0..max_stream_attempts {
                let mut stream = current_resp.bytes_stream();
                let mut stream_err: Option<anyhow::Error> = None;

                loop {
                    let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                        tokio::select! {
                            biased;
                            _ = ctx.wait_aborted() => bail!("任务已取消"),
                            chunk = stream.next() => chunk,
                        }
                    } else {
                        stream.next().await
                    };
                    let Some(chunk_res) = next_chunk else {
                        break;
                    };
                    match chunk_res {
                        Ok(chunk) => {
                            writer.write_all(&chunk).await?;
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
                    if stream_attempt + 1 >= max_stream_attempts {
                        return Err(err);
                    }
                    let _ = writer.flush().await;
                    crate::metrics::record_gdrive_retry("GET", "stream_resume");
                    if opts.policy.sleep_on_retry
                        && self
                            .sleep_retry_backoff(
                                self.transfer_backoff_duration(stream_attempt),
                                abort_ctx,
                            )
                            .await
                            .is_some()
                    {
                        bail!("任务已取消");
                    }

                    let range_start = (total_bytes > 0).then_some(total_bytes);
                    match self
                        .download_file_stream_from_url_with_range(
                            acc,
                            url,
                            file_id,
                            range_start,
                            opts,
                        )
                        .await
                    {
                        Ok(next_resp) => {
                            if next_resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                                reset_part_writer(&mut writer).await?;
                                total_bytes = 0;
                                expected_len = next_resp.content_length();
                            }
                            current_resp = next_resp;
                            continue;
                        }
                        Err(retry_err) => {
                            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                                return Err(retry_err);
                            }
                            if range_start.is_some()
                                && retry_err.to_string().contains("(416")
                            {
                                reset_part_writer(&mut writer).await?;
                                total_bytes = 0;
                                let fresh_resp = self
                                    .download_file_stream_from_url_with_range(
                                        acc, url, file_id, None, opts,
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

                writer.flush().await?;
                let std_file = writer.into_inner().into_std().await;
                crate::path_utils::sync_file_perms_from_parent(&std_file, parent);
                drop(std_file);
                tokio::fs::rename(&io_part_path, &io_target).await?;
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
                let _ = tokio::fs::remove_file(&io_part_path).await;
                guard.disarm();
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compact_download_part_name_is_bounded_and_ends_with_part() {
        let name = compact_download_part_name();
        assert!(name.starts_with(".sfd_"));
        assert!(name.ends_with(".part"));
        assert_eq!(name.len(), 20, "compact .part filename must be 20 chars");
    }
}
