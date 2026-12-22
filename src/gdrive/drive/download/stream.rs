use super::{StreamDownloadOptions, StreamDownloadRetryPolicy};
use crate::gdrive::drive::{is_retryable_transfer_status, GdriveDriveClient};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

impl GdriveDriveClient<'_> {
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
        let url = self.inner.drive_v3_url(&format!("/files/{}", file_id));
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

    pub(super) async fn download_file_stream_from_url_with_range(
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
        let client = self.inner.get_transfer_client();
        let max_attempts = opts.policy.max_http_attempts.max(1);
        let mut attempt = 0u32;
        let mut refreshed_auth = false;
        loop {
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
            let token = match self
                .inner
                .auth()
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
                    let retry_after = self.inner.parse_retry_after_headers(resp.headers());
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
                            .inner
                            .auth()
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
                            self.inner.apply_retry_after_cooldown(&acc.id, ra);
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
                            let dur = compute_rate_limit_delay(local_dur, retry_after);
                            if self
                                .inner
                                .sleep_retry_backoff(dur, abort_ctx)
                                .await
                                .is_some()
                            {
                                bail!("任务已取消");
                            }
                        }
                        attempt += 1;
                        continue;
                    }
                    bail!("下载文件 {} 失败 ({})：{}", file_id, status, txt);
                }
                Err(e) => {
                    if attempt + 1 < max_attempts {
                        crate::metrics::record_gdrive_retry("GET", "network");
                        if opts.policy.sleep_on_retry
                            && self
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
                        attempt += 1;
                        continue;
                    }
                    return Err(
                        anyhow::Error::new(e).context(format!("下载文件 {} 发生网络错误", file_id))
                    );
                }
            }
        }
    }
}
