use super::transfer_policy::{
    is_retryable_transfer_status, transfer_retry_reason, TransferRetryCtx, TransferSuccessOutcome,
    TRANSFER_MAX_RETRIES,
};
use super::GdriveDriveClient;
use crate::gdrive::http::{
    compute_rate_limit_delay, extract_google_api_error_summary, read_bounded_error_text,
    MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::{classify_error, ControlledTokenOutcome, PoolErrorKind};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use std::future::Future;

impl GdriveDriveClient<'_> {
    /// Shared retry loop for single-shot transfer operations (`download_file_bytes` and
    /// `upload_metadata_file`). Acquires a per-account rate slot on each attempt, refreshes an
    /// expired token once on HTTP 401, retries transient 429/403-rate-limit/5xx/network errors up
    /// to `TRANSFER_MAX_RETRIES`, and propagates `Retry-After` cooldowns.
    pub(in crate::gdrive) async fn execute_transfer_with_retry<
        T,
        SendFn,
        SendFut,
        HandleFn,
        HandleFut,
    >(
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
                    self.retry_or_fail_network(&ctx, attempt, anyhow::Error::new(e))
                        .await?;
                    continue;
                }
            };

            if resp.status().is_success() {
                match on_success(resp).await? {
                    TransferSuccessOutcome::Done(value) => return Ok(value),
                    TransferSuccessOutcome::RetryNetwork(err) => {
                        self.retry_or_fail_network(&ctx, attempt, err).await?;
                        continue;
                    }
                }
            }

            self.handle_transfer_http_error(acc, &ctx, resp, attempt, &mut refreshed_auth)
                .await?;
        }

        bail!("{} 超过最大重试次数", ctx.network_err_prefix)
    }

    async fn retry_or_fail_network(
        &self,
        ctx: &TransferRetryCtx<'_>,
        attempt: u32,
        err: anyhow::Error,
    ) -> Result<()> {
        if attempt + 1 < TRANSFER_MAX_RETRIES {
            crate::metrics::record_gdrive_retry(ctx.method_label, "network");
            if self
                .inner
                .sleep_retry_backoff(self.transfer_backoff_duration(attempt), ctx.abort_ctx)
                .await
                .is_some()
            {
                bail!("任务已取消");
            }
            return Ok(());
        }
        Err(err.context(format!("{} 发生网络错误", ctx.network_err_prefix)))
    }

    async fn handle_transfer_http_error(
        &self,
        acc: &GoogleAccount,
        ctx: &TransferRetryCtx<'_>,
        resp: reqwest::Response,
        attempt: u32,
        refreshed_auth: &mut bool,
    ) -> Result<()> {
        let abort_ctx = ctx.abort_ctx;
        let status = resp.status();
        let retry_after = self.inner.parse_retry_after_headers(resp.headers());
        let txt = match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await
        {
            Ok(t) => t,
            Err(_) => bail!("任务已取消"),
        };

        if status == reqwest::StatusCode::UNAUTHORIZED
            && !*refreshed_auth
            && attempt + 1 < TRANSFER_MAX_RETRIES
        {
            *refreshed_auth = true;
            crate::metrics::record_gdrive_retry(ctx.method_label, "401");
            match self
                .inner
                .auth()
                .get_access_token_controlled(acc, true, abort_ctx)
                .await
            {
                Ok(ControlledTokenOutcome::Token(_)) => return Ok(()),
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
                        classify_error(&format!("{:#}", refresh_err)),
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
            crate::metrics::record_gdrive_retry(ctx.method_label, transfer_retry_reason(status));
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
            return Ok(());
        }

        tracing::warn!(
            operation = ctx.operation,
            target = %ctx.target_label,
            status = status.as_u16(),
            body_snippet = %crate::outbound::truncate_body_for_log(&txt, 512),
            "Google Drive transfer returned non-success status"
        );
        match extract_google_api_error_summary(&txt) {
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
}
