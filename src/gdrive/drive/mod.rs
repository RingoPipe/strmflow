mod changes;
mod download;
mod files;
mod upload;

pub(crate) use changes::check_incomplete_search;
#[cfg(test)]
pub(crate) use changes::should_include_change_for_drive;
pub use changes::{
    watch_register_http_error, DriveChangeEntry, SharedDriveBrief, WatchRegistration,
};
#[cfg(test)]
pub(in crate::gdrive) use download::MAX_DOWNLOAD_FILE_BYTES;
pub(in crate::gdrive) use download::{StreamDownloadOptions, StreamDownloadRetryPolicy};
pub(in crate::gdrive) use files::parse_file_json;
pub use files::{classify_drive_capabilities, MetadataUploadSpec};
#[cfg(test)]
pub(in crate::gdrive) use upload::ResumableUploadRequest;
#[allow(unused_imports)]
pub use upload::{ResumableUploadSpec, RESUMABLE_UPLOAD_CHUNK_SIZE};

use super::http::{read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES};
use super::{ControlledTokenOutcome, HubInner, PoolErrorKind, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use std::future::Future;

/// Zero-cost borrowed client for single-account Google Drive file, change, watch, download, and
/// resumable upload APIs.
#[derive(Clone, Copy)]
pub struct GdriveDriveClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}

const TRANSFER_MAX_RETRIES: u32 = 4;

pub(super) struct TransferRetryCtx<'a> {
    pub method_label: &'static str,
    pub operation: &'static str,
    pub target_label: &'a str,
    pub http_err_prefix: &'static str,
    pub network_err_prefix: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

pub(super) enum TransferSuccessOutcome<T> {
    Done(T),
    RetryNetwork(anyhow::Error),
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

impl GdriveDriveClient<'_> {
    fn transfer_backoff_duration(&self, attempt: u32) -> std::time::Duration {
        let jitter = rand::Rng::gen_range(&mut rand::thread_rng(), 150..650);
        let default_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
        self.inner.compute_backoff_duration(default_ms)
    }

    /// Shared retry loop for single-shot transfer operations (`download_file_bytes` and
    /// `upload_metadata_file`). Acquires a per-account rate slot on each attempt, refreshes an
    /// expired token once on HTTP 401, retries transient 429/403-rate-limit/5xx/network errors up
    /// to `TRANSFER_MAX_RETRIES`, and propagates `Retry-After` cooldowns.
    pub(super) async fn execute_transfer_with_retry<T, SendFn, SendFut, HandleFn, HandleFut>(
        &self,
        acc: &GoogleAccount,
        ctx: TransferRetryCtx<'_>,
        mut send_attempt: SendFn,
        mut on_success: HandleFn,
    ) -> Result<T>
    where
        SendFn: FnMut(String) -> SendFut,
        SendFut: Future<Output = std::result::Result<reqwest::Response, reqwest::Error>>,
        HandleFn: FnMut(reqwest::Response) -> HandleFut,
        HandleFut: Future<Output = Result<TransferSuccessOutcome<T>>>,
    {
        let mut refreshed_auth = false;
        let abort_ctx = ctx.abort_ctx;

        for attempt in 0..TRANSFER_MAX_RETRIES {
            if abort_ctx.and_then(|c| c.check_aborted()).is_some()
                || self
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

            let req_fut = send_attempt(token);
            let send_res = if let Some(ac) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    _ = ac.wait_aborted() => bail!("任务已取消"),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };
            let resp = match send_res {
                Ok(r) => r,
                Err(e) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(ctx.method_label, "network");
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
                    return Err(anyhow::Error::new(e)
                        .context(format!("{} network error", ctx.network_err_prefix)));
                }
            };

            let status = resp.status();
            if status.is_success() {
                match on_success(resp).await? {
                    TransferSuccessOutcome::Done(value) => return Ok(value),
                    TransferSuccessOutcome::RetryNetwork(err) => {
                        if attempt + 1 < TRANSFER_MAX_RETRIES {
                            crate::metrics::record_gdrive_retry(ctx.method_label, "network");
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
                        return Err(
                            err.context(format!("{} network error", ctx.network_err_prefix))
                        );
                    }
                }
            }

            let retry_after = self.inner.parse_retry_after_headers(resp.headers());
            let txt =
                match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await {
                    Ok(t) => t,
                    Err(_) => bail!("任务已取消"),
                };
            if status == reqwest::StatusCode::UNAUTHORIZED
                && !refreshed_auth
                && attempt + 1 < TRANSFER_MAX_RETRIES
            {
                refreshed_auth = true;
                crate::metrics::record_gdrive_retry(ctx.method_label, "401");
                match self
                    .inner
                    .auth()
                    .get_access_token_controlled(acc, true, abort_ctx)
                    .await
                {
                    Ok(ControlledTokenOutcome::Token(_)) => continue,
                    Ok(ControlledTokenOutcome::Aborted(_)) => bail!("任务已取消"),
                    Err(refresh_err) => {
                        tracing::warn!(
                            account_id = %acc.id,
                            operation = ctx.operation,
                            target = %ctx.target_label,
                            error = %refresh_err,
                            "Token refresh failed after HTTP 401 during transfer"
                        );
                        if matches!(
                            super::classify_error(&format!("{:#}", refresh_err)),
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
                    self.inner.apply_retry_after_cooldown(&acc.id, ra);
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
                crate::metrics::record_gdrive_retry(ctx.method_label, reason);
                let local_dur = self.transfer_backoff_duration(attempt);
                let dur = super::http::compute_rate_limit_delay(local_dur, retry_after);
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

            tracing::warn!(
                operation = ctx.operation,
                target = %ctx.target_label,
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&txt, 512),
                "Google Drive transfer returned non-success status"
            );
            match super::http::extract_google_api_error_summary(&txt) {
                Some(summary) => {
                    bail!(
                        "{} (HTTP {})：{}",
                        ctx.http_err_prefix,
                        status.as_u16(),
                        summary
                    )
                }
                None => bail!("{} (HTTP {})", ctx.http_err_prefix, status.as_u16()),
            }
        }

        bail!("{} max retries exceeded", ctx.network_err_prefix)
    }
}
