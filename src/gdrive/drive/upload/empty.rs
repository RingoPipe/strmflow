use super::session::ResumableUploadSession;
use super::RESUMABLE_CHUNK_MAX_RETRIES;
use crate::gdrive::drive::{is_retryable_transfer_status, parse_file_json, GdriveDriveClient};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_bytes, read_bounded_error_text, BoundedBodyError,
    MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use crate::gdrive::ControlledTokenOutcome;
use crate::models::CloudNode;
use anyhow::{anyhow, bail, Result};

impl GdriveDriveClient<'_> {
    pub(super) async fn upload_empty_file(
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
                                    "断点续传空文件失败：{}",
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
                                return Err(anyhow::Error::new(e)
                                    .context("断点续传空文件读取响应体时发生网络错误"));
                            }
                            Err(BoundedBodyError::Aborted(_)) => {
                                bail!("任务已取消");
                            }
                        };
                        match serde_json::from_slice::<serde_json::Value>(&bytes) {
                            Ok(val) => {
                                return parse_file_json(&val, session.drive_id)
                                    .ok_or_else(|| anyhow!("解析已上传的文件节点信息失败"));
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
                                    "断点续传空文件完成响应 JSON 被截断（意外到达末尾）"
                                } else {
                                    "断点续传空文件完成响应 JSON 格式无效"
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
                        let dur = compute_rate_limit_delay(local_dur, retry_after);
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
                    bail!("断点续传空文件失败 ({})：{}", status, txt);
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
                    return Err(anyhow::Error::new(e).context("断点续传空文件发生网络错误"));
                }
            }
        }
        bail!("断点续传空文件超过最大重试次数")
    }
}
