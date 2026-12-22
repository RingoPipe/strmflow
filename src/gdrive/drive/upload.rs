use super::super::http::{
    drain_and_discard_response, read_bounded_bytes, read_bounded_error_text, BoundedBodyError,
    MAX_GDRIVE_DRAIN_BYTES, MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use super::super::{ControlledTokenOutcome, RequestAbortCtx};
use super::GdriveDriveClient;
use super::{is_retryable_transfer_status, TRANSFER_MAX_RETRIES};
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::json;
use std::io::SeekFrom;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

pub const RESUMABLE_UPLOAD_CHUNK_SIZE: usize = 8 * 1024 * 1024;
const RESUMABLE_CHUNK_MAX_RETRIES: u32 = 5;
const RESUMABLE_MAX_STALL_RETRIES: u32 = 3;

enum ResumableQueryOutcome {
    Completed(CloudNode),
    CommittedOffset(u64),
    SessionGone(String),
    Unauthorized,
    RateLimited {
        retry_after: Option<Duration>,
        reason: &'static str,
    },
    TransientError,
    Aborted,
}

enum ChunkSendOutcome {
    Completed(Box<CloudNode>),
    Progressed,
}

enum ReconcileOutcome {
    Completed(Box<CloudNode>),
    Adjusted,
    RetrySameChunk,
}

#[derive(Clone, Copy)]
pub struct ResumableUploadSpec<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
    pub source_path: &'a Path,
    pub control: Option<&'a JobControl>,
}

pub(in crate::gdrive) struct ResumableUploadRequest<'a> {
    pub(in crate::gdrive) init_url: &'a str,
    pub(in crate::gdrive) drive_id: &'a str,
    pub(in crate::gdrive) parent_id: &'a str,
    pub(in crate::gdrive) existing_file_id: Option<&'a str>,
    pub(in crate::gdrive) file_name: &'a str,
    pub(in crate::gdrive) source_path: &'a Path,
    pub(in crate::gdrive) chunk_size: usize,
    pub(in crate::gdrive) control: Option<&'a JobControl>,
}

struct ResumableUploadSession<'a> {
    acc: &'a GoogleAccount,
    drive_id: &'a str,
    mime: String,
    total_size: u64,
    client: reqwest::Client,
    session_uri: String,
    token: String,
    offset: u64,
    stall_count: u32,
    control: Option<&'a JobControl>,
}

impl<'a> ResumableUploadSession<'a> {
    fn abort_ctx(&self) -> Option<RequestAbortCtx<'a>> {
        self.control.map(|c| RequestAbortCtx::from_control(Some(c)))
    }
}

fn parse_resumable_range_next_offset(range_header: &str) -> Option<u64> {
    let trimmed = range_header.trim();
    let rest = trimmed.strip_prefix("bytes=")?;
    let (_, end_str) = rest.split_once('-')?;
    let end = end_str.trim().parse::<u64>().ok()?;
    end.checked_add(1)
}

impl GdriveDriveClient<'_> {
    async fn query_resumable_upload_offset(
        &self,
        session: &ResumableUploadSession<'_>,
    ) -> ResumableQueryOutcome {
        let abort_ctx = session.abort_ctx();
        if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
            return ResumableQueryOutcome::Aborted;
        }
        if self
            .inner
            .acquire_rate_slot_for_controlled(session.acc, abort_ctx)
            .await
            .is_err()
        {
            return ResumableQueryOutcome::Aborted;
        }
        let req_fut = session
            .client
            .put(&session.session_uri)
            .bearer_auth(&session.token)
            .header("Content-Length", "0")
            .header("Content-Range", format!("bytes */{}", session.total_size))
            .body(Vec::<u8>::new())
            .send();
        let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                _ = ctx.wait_aborted() => return ResumableQueryOutcome::Aborted,
                r = req_fut => r,
            }
        } else {
            req_fut.await
        };
        let resp = match send_res {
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
                .min(session.total_size);
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            return ResumableQueryOutcome::CommittedOffset(committed);
        }
        if status.is_success() {
            match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx).await {
                Ok(bytes) => {
                    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        if let Some(node) = super::parse_file_json(&val, session.drive_id) {
                            return ResumableQueryOutcome::Completed(node);
                        }
                    }
                    return ResumableQueryOutcome::TransientError;
                }
                Err(BoundedBodyError::Aborted(_)) => return ResumableQueryOutcome::Aborted,
                Err(_) => return ResumableQueryOutcome::TransientError,
            }
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            return ResumableQueryOutcome::Unauthorized;
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let retry_after = self.inner.parse_retry_after_headers(resp.headers());
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            if let Some(ra) = retry_after {
                self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
            }
            return ResumableQueryOutcome::RateLimited {
                retry_after,
                reason: "429",
            };
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            let retry_after = self.inner.parse_retry_after_headers(resp.headers());
            let txt =
                match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await {
                    Ok(t) => t,
                    Err(_) => return ResumableQueryOutcome::Aborted,
                };
            if is_retryable_transfer_status(status, &txt) {
                if let Some(ra) = retry_after {
                    self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
                }
                return ResumableQueryOutcome::RateLimited {
                    retry_after,
                    reason: "403_rate_limit",
                };
            }
            return ResumableQueryOutcome::TransientError;
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            let txt =
                match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await {
                    Ok(t) => t,
                    Err(_) => return ResumableQueryOutcome::Aborted,
                };
            return ResumableQueryOutcome::SessionGone(format!(
                "Resumable upload session expired or gone ({}): {}",
                status, txt
            ));
        }
        if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
            .await
            .is_err()
        {
            return ResumableQueryOutcome::Aborted;
        }
        ResumableQueryOutcome::TransientError
    }

    /// Streams a local file to Google Drive using the Resumable Upload protocol in fixed-size chunks
    /// (default 8 MiB), avoiding full-file buffering in RAM.
    /// Strictly guarded by `account.read_only_lock`.
    pub async fn upload_file_resumable(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        source_path: &Path,
    ) -> Result<CloudNode> {
        self.upload_file_resumable_controlled(
            acc,
            ResumableUploadSpec {
                drive_id,
                parent_id,
                existing_file_id,
                file_name,
                source_path,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_file_resumable_controlled(
        &self,
        acc: &GoogleAccount,
        spec: ResumableUploadSpec<'_>,
    ) -> Result<CloudNode> {
        let init_url = if let Some(fid) = spec.existing_file_id {
            self.inner.api_url(&format!(
                "/upload/drive/v3/files/{}?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                fid
            ))
        } else {
            self.inner.api_url(
                "/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
            )
        };
        self.upload_file_resumable_to_url(
            acc,
            ResumableUploadRequest {
                init_url: &init_url,
                drive_id: spec.drive_id,
                parent_id: spec.parent_id,
                existing_file_id: spec.existing_file_id,
                file_name: spec.file_name,
                source_path: spec.source_path,
                chunk_size: RESUMABLE_UPLOAD_CHUNK_SIZE,
                control: spec.control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn upload_file_resumable_to_url(
        &self,
        acc: &GoogleAccount,
        req: ResumableUploadRequest<'_>,
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "Account '{}' has Read-Only Lock enabled! Disable read_only_lock to upload files to Google Drive.",
                acc.name
            );
        }

        let mut file = tokio::fs::File::open(req.source_path)
            .await
            .with_context(|| {
                format!("Failed to open local file '{}'", req.source_path.display())
            })?;
        let total_size = file.metadata().await?.len();
        let mime = mime_guess::from_path(req.file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let mut session = self
            .initiate_resumable_session(acc, &req, mime, total_size)
            .await?;

        if total_size == 0 {
            return self.upload_empty_file(&mut session).await;
        }

        let eff_chunk = req.chunk_size.max(1);
        while session.offset < session.total_size {
            let to_read = (session.total_size - session.offset).min(eff_chunk as u64) as usize;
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
                    req.source_path.display(),
                    session.offset,
                    session.total_size
                );
            }
            chunk.truncate(filled);
            let chunk_bytes = axum::body::Bytes::from(chunk);

            if let ChunkSendOutcome::Completed(node) = self
                .send_resumable_chunk(&mut session, &mut file, chunk_bytes)
                .await?
            {
                return Ok(*node);
            }
        }

        bail!("Resumable upload ended without completion response")
    }

    async fn initiate_resumable_session<'a>(
        &self,
        acc: &'a GoogleAccount,
        req: &ResumableUploadRequest<'a>,
        mime: String,
        total_size: u64,
    ) -> Result<ResumableUploadSession<'a>> {
        let client = self.inner.get_transfer_client();
        let meta_json = if req.existing_file_id.is_some() {
            json!({ "name": req.file_name })
        } else {
            json!({ "name": req.file_name, "parents": [req.parent_id] })
        };
        let init_method_label = if req.existing_file_id.is_some() {
            "PATCH"
        } else {
            "POST"
        };

        let abort_ctx = req.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let mut token = match self
            .inner
            .auth()
            .get_access_token_controlled(acc, false, abort_ctx)
            .await?
        {
            ControlledTokenOutcome::Token(tok) => tok,
            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
        };
        let mut init_refreshed_auth = false;
        let mut session_uri_opt: Option<String> = None;

        for attempt in 0..TRANSFER_MAX_RETRIES {
            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                bail!("任务已取消");
            }
            if self
                .inner
                .acquire_rate_slot_for_controlled(acc, abort_ctx)
                .await
                .is_err()
            {
                bail!("任务已取消");
            }
            let init_req = if req.existing_file_id.is_some() {
                client.patch(req.init_url)
            } else {
                client.post(req.init_url)
            };
            let req_fut = init_req
                .bearer_auth(&token)
                .header("Content-Type", "application/json; charset=UTF-8")
                .header("X-Upload-Content-Type", &mime)
                .header("X-Upload-Content-Length", total_size.to_string())
                .json(&meta_json)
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
            match send_res {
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
                        let resolved = url::Url::parse(req.init_url)
                            .and_then(|base| base.join(&raw_location))
                            .map(|u| u.to_string())
                            .unwrap_or(raw_location);
                        session_uri_opt = Some(resolved);
                        break;
                    }
                    let retry_after = self.inner.parse_retry_after_headers(init_resp.headers());
                    let txt = match read_bounded_error_text(
                        init_resp,
                        MAX_GDRIVE_ERROR_BODY_BYTES,
                        abort_ctx,
                    )
                    .await
                    {
                        Ok(t) => t,
                        Err(_) => bail!("任务已取消"),
                    };
                    if init_status == reqwest::StatusCode::UNAUTHORIZED
                        && !init_refreshed_auth
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        init_refreshed_auth = true;
                        crate::metrics::record_gdrive_retry(init_method_label, "401");
                        token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(acc, true, abort_ctx)
                            .await?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    let is_retryable = is_retryable_transfer_status(init_status, &txt);
                    if is_retryable
                        && (init_status == reqwest::StatusCode::TOO_MANY_REQUESTS
                            || init_status == reqwest::StatusCode::FORBIDDEN)
                    {
                        if let Some(ra) = retry_after {
                            self.inner.apply_retry_after_cooldown(&acc.id, ra);
                        }
                    }
                    if is_retryable && attempt + 1 < TRANSFER_MAX_RETRIES {
                        let reason = if init_status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            "429"
                        } else if init_status == reqwest::StatusCode::FORBIDDEN {
                            "403_rate_limit"
                        } else {
                            "5xx"
                        };
                        crate::metrics::record_gdrive_retry(init_method_label, reason);
                        let local_dur = self.transfer_backoff_duration(attempt);
                        let dur =
                            super::super::http::compute_rate_limit_delay(local_dur, retry_after);
                        if self
                            .inner
                            .sleep_retry_backoff(dur, abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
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
                        if self
                            .inner
                            .sleep_retry_backoff(self.transfer_backoff_duration(attempt), abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    return Err(
                        anyhow::Error::new(e).context("Resumable upload initiation network error")
                    );
                }
            }
        }
        let session_uri = session_uri_opt
            .ok_or_else(|| anyhow!("Resumable upload initiation max retries exceeded"))?;

        Ok(ResumableUploadSession {
            acc,
            drive_id: req.drive_id,
            mime,
            total_size,
            client,
            session_uri,
            token,
            offset: 0,
            stall_count: 0,
            control: req.control,
        })
    }

    async fn upload_empty_file(
        &self,
        session: &mut ResumableUploadSession<'_>,
    ) -> Result<CloudNode> {
        let abort_ctx = session.abort_ctx();
        let mut empty_refreshed_auth = false;
        for attempt in 0..RESUMABLE_CHUNK_MAX_RETRIES {
            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                bail!("任务已取消");
            }
            if self
                .inner
                .acquire_rate_slot_for_controlled(session.acc, abort_ctx)
                .await
                .is_err()
            {
                bail!("任务已取消");
            }
            let req_fut = session
                .client
                .put(&session.session_uri)
                .bearer_auth(&session.token)
                .header("Content-Type", &session.mime)
                .header("Content-Length", "0")
                .header("Content-Range", "bytes */0")
                .body(Vec::<u8>::new())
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
            match send_res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let body_res =
                            read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx)
                                .await;
                        let bytes = match body_res {
                            Ok(b) => b,
                            Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                bail!(
                                    "Resumable empty file upload {}",
                                    BoundedBodyError::format_too_large(max_bytes, actual)
                                );
                            }
                            Err(BoundedBodyError::Transport(e)) => {
                                if attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                                    crate::metrics::record_gdrive_retry("PUT", "network");
                                    if self
                                        .inner
                                        .sleep_retry_backoff(
                                            self.transfer_backoff_duration(attempt),
                                            abort_ctx,
                                        )
                                        .await
                                        .is_some()
                                    {
                                        bail!("任务已取消");
                                    }
                                    continue;
                                }
                                return Err(anyhow::Error::new(e).context(
                                    "Resumable empty file upload response body read network error",
                                ));
                            }
                            Err(BoundedBodyError::Aborted(_)) => {
                                bail!("任务已取消");
                            }
                        };
                        match serde_json::from_slice::<serde_json::Value>(&bytes) {
                            Ok(val) => {
                                return super::parse_file_json(&val, session.drive_id)
                                    .ok_or_else(|| anyhow!("Failed to parse uploaded file node"));
                            }
                            Err(e) => {
                                if attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                                    crate::metrics::record_gdrive_retry("PUT", "empty_retry");
                                    if self
                                        .inner
                                        .sleep_retry_backoff(
                                            self.transfer_backoff_duration(attempt),
                                            abort_ctx,
                                        )
                                        .await
                                        .is_some()
                                    {
                                        bail!("任务已取消");
                                    }
                                    continue;
                                }
                                let ctx = if e.is_eof() {
                                    "Resumable empty file upload truncated completion JSON (unexpected EOF)"
                                } else {
                                    "Resumable empty file upload invalid completion JSON"
                                };
                                return Err(anyhow::Error::new(e).context(ctx));
                            }
                        }
                    }
                    let retry_after = self.inner.parse_retry_after_headers(resp.headers());
                    let txt =
                        match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx)
                            .await
                        {
                            Ok(t) => t,
                            Err(_) => bail!("任务已取消"),
                        };
                    if status == reqwest::StatusCode::UNAUTHORIZED
                        && !empty_refreshed_auth
                        && attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                    {
                        empty_refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("PUT", "401");
                        session.token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(session.acc, true, abort_ctx)
                            .await?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    let is_retryable = is_retryable_transfer_status(status, &txt);
                    if is_retryable
                        && (status == reqwest::StatusCode::TOO_MANY_REQUESTS
                            || status == reqwest::StatusCode::FORBIDDEN)
                    {
                        if let Some(ra) = retry_after {
                            self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
                        }
                    }
                    if is_retryable && attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry("PUT", "empty_retry");
                        let local_dur = self.transfer_backoff_duration(attempt);
                        let dur =
                            super::super::http::compute_rate_limit_delay(local_dur, retry_after);
                        if self
                            .inner
                            .sleep_retry_backoff(dur, abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    bail!("Resumable empty file upload failed ({}): {}", status, txt);
                }
                Err(e) => {
                    if attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry("PUT", "network");
                        if self
                            .inner
                            .sleep_retry_backoff(self.transfer_backoff_duration(attempt), abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    return Err(
                        anyhow::Error::new(e).context("Resumable empty file upload network error")
                    );
                }
            }
        }
        bail!("Resumable empty file upload max retries exceeded")
    }

    async fn reconcile_resumable_offset(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
    ) -> Result<ReconcileOutcome> {
        let abort_ctx = session.abort_ctx();
        let mut refreshed_auth = false;
        loop {
            match self.query_resumable_upload_offset(session).await {
                ResumableQueryOutcome::Completed(node) => {
                    return Ok(ReconcileOutcome::Completed(Box::new(node)));
                }
                ResumableQueryOutcome::CommittedOffset(committed) => {
                    if committed > session.offset {
                        session.stall_count = 0;
                        file.seek(SeekFrom::Start(committed)).await?;
                        session.offset = committed;
                        return Ok(ReconcileOutcome::Adjusted);
                    } else if committed < session.offset {
                        session.stall_count += 1;
                        if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
                            bail!(
                                "Resumable upload stalled at offset {}/{} (server rolled back to {})",
                                session.offset,
                                session.total_size,
                                committed
                            );
                        }
                        file.seek(SeekFrom::Start(committed)).await?;
                        session.offset = committed;
                        return Ok(ReconcileOutcome::Adjusted);
                    } else {
                        return Ok(ReconcileOutcome::RetrySameChunk);
                    }
                }
                ResumableQueryOutcome::SessionGone(msg) => bail!("{}", msg),
                ResumableQueryOutcome::Unauthorized => {
                    if !refreshed_auth {
                        refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("PUT", "401");
                        session.token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(session.acc, true, abort_ctx)
                            .await
                            .context("Resumable upload offset query OAuth token refresh failed")?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::RateLimited {
                    retry_after,
                    reason,
                } => {
                    crate::metrics::record_gdrive_retry("PUT", reason);
                    let local_dur = self.transfer_backoff_duration(0);
                    let dur = super::super::http::compute_rate_limit_delay(local_dur, retry_after);
                    if self
                        .inner
                        .sleep_retry_backoff(dur, abort_ctx)
                        .await
                        .is_some()
                    {
                        bail!("任务已取消");
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::TransientError => {
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::Aborted => bail!("任务已取消"),
            }
        }
    }

    async fn send_resumable_chunk(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        chunk_bytes: axum::body::Bytes,
    ) -> Result<ChunkSendOutcome> {
        let abort_ctx = session.abort_ctx();
        let filled = chunk_bytes.len();
        let end = session.offset + filled as u64 - 1;
        let content_range = format!("bytes {}-{}/{}", session.offset, end, session.total_size);
        let mut chunk_refreshed_auth = false;

        for chunk_attempt in 0..RESUMABLE_CHUNK_MAX_RETRIES {
            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                bail!("任务已取消");
            }
            if self
                .inner
                .acquire_rate_slot_for_controlled(session.acc, abort_ctx)
                .await
                .is_err()
            {
                bail!("任务已取消");
            }
            let req_fut = session
                .client
                .put(&session.session_uri)
                .bearer_auth(&session.token)
                .header("Content-Type", &session.mime)
                .header("Content-Range", &content_range)
                .body(chunk_bytes.clone())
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
                        if next_offset > session.total_size {
                            bail!(
                                "Resumable upload server reported out-of-bounds offset {} > {}",
                                next_offset,
                                session.total_size
                            );
                        }
                        if next_offset <= session.offset {
                            session.stall_count += 1;
                            if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
                                bail!(
                                    "Resumable upload stalled at offset {}/{} (server committed {})",
                                    session.offset,
                                    session.total_size,
                                    next_offset
                                );
                            }
                            if self
                                .inner
                                .sleep_retry_backoff(
                                    self.transfer_backoff_duration(session.stall_count - 1),
                                    abort_ctx,
                                )
                                .await
                                .is_some()
                            {
                                bail!("任务已取消");
                            }
                        } else {
                            session.stall_count = 0;
                        }
                        if next_offset != session.offset + filled as u64 {
                            file.seek(SeekFrom::Start(next_offset)).await?;
                        }
                        session.offset = next_offset;
                        return Ok(ChunkSendOutcome::Progressed);
                    }
                    if status.is_success() {
                        let body_res =
                            read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx)
                                .await;
                        let body_err: anyhow::Error = match body_res {
                            Ok(bytes) => {
                                match serde_json::from_slice::<serde_json::Value>(&bytes) {
                                    Ok(val) => {
                                        let node = super::parse_file_json(&val, session.drive_id)
                                            .ok_or_else(|| {
                                            anyhow!("Failed to parse uploaded file node")
                                        })?;
                                        return Ok(ChunkSendOutcome::Completed(Box::new(node)));
                                    }
                                    Err(e) => {
                                        let ctx = if e.is_eof() {
                                            format!(
                                                "Resumable upload chunk ({}) truncated completion JSON (unexpected EOF)",
                                                content_range
                                            )
                                        } else {
                                            format!(
                                                "Resumable upload chunk ({}) invalid completion JSON",
                                                content_range
                                            )
                                        };
                                        anyhow::Error::new(e).context(ctx)
                                    }
                                }
                            }
                            Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                bail!(
                                    "Resumable upload chunk ({}) {}",
                                    content_range,
                                    BoundedBodyError::format_too_large(max_bytes, actual)
                                );
                            }
                            Err(BoundedBodyError::Transport(e)) => {
                                let msg = format!(
                                    "Resumable upload chunk ({}) completion body read network error",
                                    content_range
                                );
                                anyhow::Error::new(e).context(msg)
                            }
                            Err(BoundedBodyError::Aborted(_)) => {
                                bail!("任务已取消");
                            }
                        };
                        crate::metrics::record_gdrive_retry("PUT", "network");
                        if chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                            && self
                                .inner
                                .sleep_retry_backoff(
                                    self.transfer_backoff_duration(chunk_attempt),
                                    abort_ctx,
                                )
                                .await
                                .is_some()
                        {
                            bail!("任务已取消");
                        }
                        match self.reconcile_resumable_offset(session, file).await? {
                            ReconcileOutcome::Completed(node) => {
                                return Ok(ChunkSendOutcome::Completed(node));
                            }
                            ReconcileOutcome::Adjusted => return Ok(ChunkSendOutcome::Progressed),
                            ReconcileOutcome::RetrySameChunk => {
                                if chunk_attempt + 1 >= RESUMABLE_CHUNK_MAX_RETRIES {
                                    return Err(body_err);
                                }
                                continue;
                            }
                        }
                    }
                    let retry_after = self.inner.parse_retry_after_headers(resp.headers());
                    let txt =
                        match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx)
                            .await
                        {
                            Ok(t) => t,
                            Err(_) => bail!("任务已取消"),
                        };
                    if status == reqwest::StatusCode::UNAUTHORIZED
                        && !chunk_refreshed_auth
                        && chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
                    {
                        chunk_refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("PUT", "401");
                        session.token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(session.acc, true, abort_ctx)
                            .await?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    let is_retryable = is_retryable_transfer_status(status, &txt);
                    if is_retryable
                        && (status == reqwest::StatusCode::TOO_MANY_REQUESTS
                            || status == reqwest::StatusCode::FORBIDDEN)
                    {
                        if let Some(ra) = retry_after {
                            self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
                        }
                    }
                    if is_retryable && chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
                        let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            "429"
                        } else if status == reqwest::StatusCode::FORBIDDEN {
                            "403_rate_limit"
                        } else {
                            "5xx"
                        };
                        crate::metrics::record_gdrive_retry("PUT", reason);
                        let local_dur = self.transfer_backoff_duration(chunk_attempt);
                        let dur =
                            super::super::http::compute_rate_limit_delay(local_dur, retry_after);
                        if self
                            .inner
                            .sleep_retry_backoff(dur, abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            continue;
                        }
                        match self.reconcile_resumable_offset(session, file).await? {
                            ReconcileOutcome::Completed(node) => {
                                return Ok(ChunkSendOutcome::Completed(node));
                            }
                            ReconcileOutcome::Adjusted => return Ok(ChunkSendOutcome::Progressed),
                            ReconcileOutcome::RetrySameChunk => continue,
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
                    if self
                        .inner
                        .sleep_retry_backoff(
                            self.transfer_backoff_duration(chunk_attempt),
                            abort_ctx,
                        )
                        .await
                        .is_some()
                    {
                        bail!("任务已取消");
                    }
                    match self.reconcile_resumable_offset(session, file).await? {
                        ReconcileOutcome::Completed(node) => {
                            return Ok(ChunkSendOutcome::Completed(node));
                        }
                        ReconcileOutcome::Adjusted => return Ok(ChunkSendOutcome::Progressed),
                        ReconcileOutcome::RetrySameChunk => continue,
                    }
                }
            }
        }

        bail!(
            "Resumable upload chunk ({}) max retries exceeded",
            content_range
        )
    }
}
