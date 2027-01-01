use super::super::{
    format_google_api_hard_error, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use super::spec::{AttemptCtx, RetryStep};
use crate::gdrive::transport::redact_url_for_display;
use crate::gdrive::{ControlledJsonOutcome, ControlledTokenOutcome, HubInner};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use reqwest::{Response, StatusCode};

fn is_rate_limit_error(status: StatusCode, err_text: &str) -> bool {
    (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
        && (err_text.contains("rateLimitExceeded")
            || err_text.contains("userRateLimitExceeded")
            || status == StatusCode::TOO_MANY_REQUESTS)
}

impl HubInner {
    pub(super) async fn handle_error_response(
        &self,
        acc: &GoogleAccount,
        resp: Response,
        ctx: &AttemptCtx<'_>,
    ) -> Result<RetryStep> {
        let status = resp.status();
        let retry_after = self.parse_retry_after_headers(resp.headers());
        let err_text =
            match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, ctx.abort_ctx).await {
                Ok(t) => t,
                Err(reason) => {
                    return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)));
                }
            };

        let max_401_attempt = if ctx.retry_transient { 2 } else { 1 };
        if status == StatusCode::UNAUTHORIZED
            && ctx.attempt < max_401_attempt
            && ctx.has_more_attempts()
        {
            return self.handle_unauthorized_refresh(acc, ctx).await;
        }

        if is_rate_limit_error(status, &err_text) {
            if let Some(ra) = retry_after {
                self.apply_retry_after_cooldown(&acc.id, ra);
            }
            if !ctx.retry_transient {
                bail!(
                    "{}",
                    format_google_api_hard_error(ctx.url, status.as_u16(), &err_text)
                );
            }
            let (label, reason) = if status == StatusCode::TOO_MANY_REQUESTS {
                ("HTTP 429", "429")
            } else {
                ("HTTP 403 rateLimitExceeded", "403_rate_limit")
            };
            crate::metrics::record_gdrive_retry(ctx.method_label, reason);
            if ctx.has_more_attempts() {
                let dur = self.rate_limit_retry_backoff(ctx.attempt, retry_after);
                if ctx.max_retry_delay.is_some_and(|cap| dur > cap) {
                    bail!(
                        "{}",
                        format_google_api_hard_error(ctx.url, status.as_u16(), &err_text)
                    );
                }
                let safe_url = redact_url_for_display(ctx.url);
                tracing::warn!(
                    account_id = %acc.id,
                    method = ctx.method_label,
                    url = %safe_url,
                    status = status.as_u16(),
                    reason,
                    attempt = ctx.attempt + 1,
                    backoff_ms = dur.as_millis() as u64,
                    "Google API rate-limited; sleeping before retry"
                );
                if let Some(abort_reason) = self.sleep_retry_backoff(dur, ctx.abort_ctx).await {
                    return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(
                        abort_reason,
                    )));
                }
            }
            return Ok(RetryStep::Continue(Some(label.to_string())));
        }

        if status.is_server_error() {
            if !ctx.retry_transient {
                bail!(
                    "{}",
                    format_google_api_hard_error(ctx.url, status.as_u16(), &err_text)
                );
            }
            let label = format!("HTTP {}", status.as_u16());
            crate::metrics::record_gdrive_retry(ctx.method_label, "5xx");
            if ctx.has_more_attempts() {
                let dur = self.server_error_retry_backoff(ctx.attempt, ctx.max_retry_delay);
                let safe_url = redact_url_for_display(ctx.url);
                tracing::warn!(
                    account_id = %acc.id,
                    method = ctx.method_label,
                    url = %safe_url,
                    status = status.as_u16(),
                    attempt = ctx.attempt + 1,
                    backoff_ms = dur.as_millis() as u64,
                    "Google API server error; sleeping before retry"
                );
                if let Some(abort_reason) = self.sleep_retry_backoff(dur, ctx.abort_ctx).await {
                    return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(
                        abort_reason,
                    )));
                }
            }
            return Ok(RetryStep::Continue(Some(label)));
        }

        // Hard permission / 404 Drive Not Found errors must fail loudly (circuit breaker safe).
        let safe_url = redact_url_for_display(ctx.url);
        tracing::warn!(
            url = %safe_url,
            status = status.as_u16(),
            body_snippet = %crate::outbound::truncate_body_for_log(&err_text, 512),
            "Google API returned hard error response"
        );
        bail!(
            "{}",
            format_google_api_hard_error(ctx.url, status.as_u16(), &err_text)
        );
    }

    async fn handle_unauthorized_refresh(
        &self,
        acc: &GoogleAccount,
        ctx: &AttemptCtx<'_>,
    ) -> Result<RetryStep> {
        crate::metrics::record_gdrive_retry(ctx.method_label, "401");
        match self
            .auth()
            .get_access_token_controlled(acc, true, ctx.abort_ctx)
            .await
        {
            Ok(ControlledTokenOutcome::Token(_)) => Ok(RetryStep::Continue(None)),
            Ok(ControlledTokenOutcome::Aborted(reason)) => {
                Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)))
            }
            Err(refresh_err) => {
                let safe_url = redact_url_for_display(ctx.url);
                tracing::warn!(
                    account_id = %acc.id,
                    method = ctx.method_label,
                    url = %safe_url,
                    error = %refresh_err,
                    "Token refresh failed after HTTP 401 during {}",
                    ctx.exhaust_label
                );
                Err(refresh_err.context(format!(
                    "{} 刷新 OAuth 令牌失败（{}）",
                    ctx.exhaust_label, safe_url
                )))
            }
        }
    }

    pub(super) async fn handle_transport_error(
        &self,
        err: reqwest::Error,
        ctx: &AttemptCtx<'_>,
    ) -> Result<RetryStep> {
        if !ctx.retry_transient || !ctx.has_more_attempts() {
            return Err(err.without_url().into());
        }
        crate::metrics::record_gdrive_retry(ctx.method_label, "network");
        let dur = self.linear_retry_backoff(ctx.attempt, ctx.max_retry_delay);
        if let Some(reason) = self.sleep_retry_backoff(dur, ctx.abort_ctx).await {
            return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)));
        }
        Ok(RetryStep::Continue(None))
    }
}
