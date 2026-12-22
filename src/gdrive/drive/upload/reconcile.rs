use super::session::{parse_resumable_range_next_offset, ResumableUploadSession};
use super::RESUMABLE_MAX_STALL_RETRIES;
use crate::gdrive::drive::{is_retryable_transfer_status, parse_file_json, GdriveDriveClient};
use crate::gdrive::http::{
    compute_rate_limit_delay, drain_and_discard_response, read_bounded_bytes,
    read_bounded_error_text, BoundedBodyError, MAX_GDRIVE_DRAIN_BYTES, MAX_GDRIVE_ERROR_BODY_BYTES,
    MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use crate::gdrive::ControlledTokenOutcome;
use crate::models::CloudNode;
use anyhow::{bail, Context, Result};
use std::io::SeekFrom;
use std::time::Duration;
use tokio::io::AsyncSeekExt;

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

pub(super) enum ReconcileOutcome {
    Completed(Box<CloudNode>),
    Adjusted,
    RetrySameChunk,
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
                        if let Some(node) = parse_file_json(&val, session.drive_id) {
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
                "断点续传会话已过期或不存在 ({})：{}",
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

    pub(super) async fn reconcile_resumable_offset(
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
                                "断点续传在偏移 {}/{} 处停滞（服务端回退至 {}）",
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
                            .context("断点续传查询偏移量时刷新 OAuth 令牌失败")?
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
                    let dur = compute_rate_limit_delay(local_dur, retry_after);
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
}
