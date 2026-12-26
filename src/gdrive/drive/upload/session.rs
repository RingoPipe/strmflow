use super::ResumableUploadRequest;
use crate::gdrive::drive::{is_retryable_transfer_status, GdriveDriveClient, TRANSFER_MAX_RETRIES};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Result};
use serde_json::json;

pub(super) struct ResumableUploadSession<'a> {
    pub(super) acc: &'a GoogleAccount,
    pub(super) drive_id: &'a str,
    pub(super) mime: String,
    pub(super) total_size: u64,
    pub(super) client: reqwest::Client,
    pub(super) session_uri: String,
    pub(super) token: String,
    pub(super) offset: u64,
    pub(super) stall_count: u32,
    pub(super) control: Option<&'a JobControl>,
}

impl<'a> ResumableUploadSession<'a> {
    pub(super) fn abort_ctx(&self) -> Option<RequestAbortCtx<'a>> {
        self.control.map(|c| RequestAbortCtx::from_control(Some(c)))
    }
}

pub(super) fn parse_resumable_range_next_offset(range_header: &str) -> Option<u64> {
    let trimmed = range_header.trim();
    let rest = trimmed.strip_prefix("bytes=")?;
    let (_, end_str) = rest.split_once('-')?;
    let end = end_str.trim().parse::<u64>().ok()?;
    end.checked_add(1)
}

impl GdriveDriveClient<'_> {
    pub(super) async fn initiate_resumable_session<'a>(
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
                            .ok_or_else(|| anyhow!("初始化断点续传失败：响应缺少 Location 请求头"))?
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
                    bail!("初始化断点续传失败 ({})：{}", init_status, txt);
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
                    return Err(anyhow::Error::new(e).context("初始化断点续传发生网络错误"));
                }
            }
        }
        let session_uri =
            session_uri_opt.ok_or_else(|| anyhow!("初始化断点续传超过最大重试次数"))?;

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
}

#[cfg(test)]
mod tests {
    use super::parse_resumable_range_next_offset;

    #[test]
    fn test_parse_resumable_range_next_offset_edge_cases() {
        assert_eq!(parse_resumable_range_next_offset("bytes=0-0"), Some(1));
        assert_eq!(
            parse_resumable_range_next_offset("  bytes=0-1048575  "),
            Some(1_048_576)
        );
        assert_eq!(parse_resumable_range_next_offset("bytes=10-20"), Some(21));
        assert_eq!(parse_resumable_range_next_offset("bytes=0- 99"), Some(100));

        // Malformed headers and u64::MAX overflow must return None cleanly.
        assert_eq!(parse_resumable_range_next_offset(""), None);
        assert_eq!(parse_resumable_range_next_offset("items=0-10"), None);
        assert_eq!(parse_resumable_range_next_offset("bytes=1024"), None);
        assert_eq!(parse_resumable_range_next_offset("bytes=0-abc"), None);
        assert_eq!(
            parse_resumable_range_next_offset(&format!("bytes=0-{}", u64::MAX)),
            None
        );
    }
}
