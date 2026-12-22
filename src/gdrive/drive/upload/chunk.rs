use super::reconcile::ReconcileOutcome;
use super::session::{parse_resumable_range_next_offset, ResumableUploadSession};
use super::{RESUMABLE_CHUNK_MAX_RETRIES, RESUMABLE_MAX_STALL_RETRIES};
use crate::gdrive::drive::{is_retryable_transfer_status, parse_file_json, GdriveDriveClient};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_bytes, read_bounded_error_text, BoundedBodyError,
    MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use crate::gdrive::ControlledTokenOutcome;
use crate::models::CloudNode;
use anyhow::{anyhow, bail, Result};
use std::io::SeekFrom;
use tokio::io::AsyncSeekExt;

pub(super) enum ChunkSendOutcome {
    Completed(Box<CloudNode>),
    Progressed,
}

impl GdriveDriveClient<'_> {
    pub(super) async fn send_resumable_chunk(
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
                                "断点续传服务端返回越界偏移量 {} > {}",
                                next_offset,
                                session.total_size
                            );
                        }
                        if next_offset <= session.offset {
                            session.stall_count += 1;
                            if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
                                bail!(
                                    "断点续传在偏移 {}/{} 处停滞（服务端已提交 {}）",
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
                                        let node = parse_file_json(&val, session.drive_id)
                                            .ok_or_else(|| {
                                                anyhow!("解析已上传的文件节点信息失败")
                                            })?;
                                        return Ok(ChunkSendOutcome::Completed(Box::new(node)));
                                    }
                                    Err(e) => {
                                        let ctx = if e.is_eof() {
                                            format!(
                                                "断点续传分片 ({}) 完成响应 JSON 被截断（意外到达末尾）",
                                                content_range
                                            )
                                        } else {
                                            format!(
                                                "断点续传分片 ({}) 完成响应 JSON 格式无效",
                                                content_range
                                            )
                                        };
                                        anyhow::Error::new(e).context(ctx)
                                    }
                                }
                            }
                            Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                bail!(
                                    "断点续传分片 ({}) 失败：{}",
                                    content_range,
                                    BoundedBodyError::format_too_large(max_bytes, actual)
                                );
                            }
                            Err(BoundedBodyError::Transport(e)) => {
                                let msg = format!(
                                    "断点续传分片 ({}) 读取完成响应体时发生网络错误",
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
                        let dur = compute_rate_limit_delay(local_dur, retry_after);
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
                        "断点续传分片 ({}) 失败 ({})：{}",
                        content_range,
                        status,
                        txt
                    );
                }
                Err(e) => {
                    if chunk_attempt + 1 >= RESUMABLE_CHUNK_MAX_RETRIES {
                        return Err(anyhow::Error::new(e)
                            .context(format!("断点续传分片 ({}) 发生网络错误", content_range)));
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

        bail!("断点续传分片 ({}) 超过最大重试次数", content_range)
    }
}
