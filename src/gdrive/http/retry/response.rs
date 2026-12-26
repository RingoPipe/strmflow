use super::super::{
    drain_and_discard_response, read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_DRAIN_BYTES,
    MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use super::spec::{AttemptCtx, RetryResponseMode, RetryStep};
use crate::gdrive::transport::redact_url_for_display;
use crate::gdrive::{ControlledJsonOutcome, HubInner};
use anyhow::{bail, Context, Result};
use reqwest::{Response, StatusCode};
use serde_json::json;

pub(super) enum SuccessResponseOutcome {
    Handled(RetryStep),
    NotSuccess(Response),
}

impl HubInner {
    pub(super) async fn handle_success_response(
        &self,
        resp: Response,
        mode: &RetryResponseMode,
        ctx: &AttemptCtx<'_>,
    ) -> Result<SuccessResponseOutcome> {
        let status = resp.status();
        match mode {
            RetryResponseMode::StrictJsonOk if status == StatusCode::OK => {
                let step = self.read_strict_json_retryable(resp, ctx).await?;
                Ok(SuccessResponseOutcome::Handled(step))
            }
            RetryResponseMode::StrictJsonOkNoBodyRetry if status == StatusCode::OK => {
                let outcome = self.read_strict_json_no_body_retry(resp, ctx).await?;
                Ok(SuccessResponseOutcome::Handled(RetryStep::Complete(
                    outcome,
                )))
            }
            RetryResponseMode::LenientJsonSuccess if status.is_success() => {
                let outcome = self.read_lenient_json_success(resp, status, ctx).await?;
                Ok(SuccessResponseOutcome::Handled(RetryStep::Complete(
                    outcome,
                )))
            }
            RetryResponseMode::EmptyOrNotFoundSuccess
                if status.is_success() || status == StatusCode::NOT_FOUND =>
            {
                if let Err(reason) =
                    drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, ctx.abort_ctx).await
                {
                    return Ok(SuccessResponseOutcome::Handled(RetryStep::Complete(
                        ControlledJsonOutcome::Aborted(reason),
                    )));
                }
                Ok(SuccessResponseOutcome::Handled(RetryStep::Complete(
                    ControlledJsonOutcome::Value(json!({})),
                )))
            }
            _ => Ok(SuccessResponseOutcome::NotSuccess(resp)),
        }
    }

    async fn read_strict_json_retryable(
        &self,
        resp: Response,
        ctx: &AttemptCtx<'_>,
    ) -> Result<RetryStep> {
        let bytes =
            match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, ctx.abort_ctx).await {
                Ok(b) => b,
                Err(BoundedBodyError::Aborted(reason)) => {
                    return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)));
                }
                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                    bail!(
                        "{} {}（{}）",
                        ctx.exhaust_label,
                        BoundedBodyError::format_too_large(max_bytes, actual),
                        redact_url_for_display(ctx.url)
                    );
                }
                Err(BoundedBodyError::Transport(e)) => {
                    if !ctx.retry_transient || !ctx.has_more_attempts() {
                        return Err(anyhow::Error::new(e).context(format!(
                            "{} 读取响应体发生网络错误（{}）",
                            ctx.exhaust_label,
                            redact_url_for_display(ctx.url)
                        )));
                    }
                    crate::metrics::record_gdrive_retry(ctx.method_label, "network");
                    let dur = self.linear_retry_backoff(ctx.attempt, ctx.max_retry_delay);
                    if let Some(reason) = self.sleep_retry_backoff(dur, ctx.abort_ctx).await {
                        return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)));
                    }
                    return Ok(RetryStep::Continue(Some("读取响应体失败".to_string())));
                }
            };

        match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(json_val) => Ok(RetryStep::Complete(ControlledJsonOutcome::Value(json_val))),
            Err(e) if e.is_eof() => {
                if !ctx.retry_transient || !ctx.has_more_attempts() {
                    return Err(anyhow::Error::new(e).context(format!(
                        "{} JSON 响应被截断（意外到达末尾）（{}）",
                        ctx.exhaust_label,
                        redact_url_for_display(ctx.url)
                    )));
                }
                crate::metrics::record_gdrive_retry(ctx.method_label, "truncated_json");
                let dur = self.linear_retry_backoff(ctx.attempt, ctx.max_retry_delay);
                if let Some(reason) = self.sleep_retry_backoff(dur, ctx.abort_ctx).await {
                    return Ok(RetryStep::Complete(ControlledJsonOutcome::Aborted(reason)));
                }
                Ok(RetryStep::Continue(Some("JSON 响应被截断".to_string())))
            }
            Err(e) => Err(anyhow::Error::new(e).context(format!(
                "{} 返回无效 JSON 响应（{}）",
                ctx.exhaust_label,
                redact_url_for_display(ctx.url)
            ))),
        }
    }

    async fn read_strict_json_no_body_retry(
        &self,
        resp: Response,
        ctx: &AttemptCtx<'_>,
    ) -> Result<ControlledJsonOutcome> {
        let bytes =
            match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, ctx.abort_ctx).await {
                Ok(b) => b,
                Err(BoundedBodyError::Aborted(reason)) => {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                    bail!(
                        "{} {}（{}）",
                        ctx.exhaust_label,
                        BoundedBodyError::format_too_large(max_bytes, actual),
                        redact_url_for_display(ctx.url)
                    );
                }
                Err(BoundedBodyError::Transport(e)) => {
                    // Never re-send non-idempotent POST requests after 200 headers arrive.
                    return Err(anyhow::Error::new(e).context(format!(
                        "{} 读取响应体发生网络错误（{}）",
                        ctx.exhaust_label,
                        redact_url_for_display(ctx.url)
                    )));
                }
            };
        let val: serde_json::Value = serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "{} 返回无效 JSON 响应（{}）",
                ctx.exhaust_label,
                redact_url_for_display(ctx.url)
            )
        })?;
        Ok(ControlledJsonOutcome::Value(val))
    }

    async fn read_lenient_json_success(
        &self,
        resp: Response,
        status: StatusCode,
        ctx: &AttemptCtx<'_>,
    ) -> Result<ControlledJsonOutcome> {
        if status == StatusCode::NO_CONTENT {
            if let Err(reason) =
                drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, ctx.abort_ctx).await
            {
                return Ok(ControlledJsonOutcome::Aborted(reason));
            }
            return Ok(ControlledJsonOutcome::Value(json!({})));
        }
        let bytes =
            match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, ctx.abort_ctx).await {
                Ok(b) => b,
                Err(BoundedBodyError::Aborted(reason)) => {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                    bail!(
                        "{} {}（{}）",
                        ctx.exhaust_label,
                        BoundedBodyError::format_too_large(max_bytes, actual),
                        redact_url_for_display(ctx.url)
                    );
                }
                Err(BoundedBodyError::Transport(e)) => {
                    // Do not re-send non-idempotent POST/PATCH writes after response headers arrive.
                    return Err(anyhow::Error::new(e).context(format!(
                        "{} 读取响应体发生网络错误（{}）",
                        ctx.exhaust_label,
                        redact_url_for_display(ctx.url)
                    )));
                }
            };
        if bytes.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(ControlledJsonOutcome::Value(json!({})));
        }
        let val: serde_json::Value = serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "{} 返回无效 JSON 响应（{}）",
                ctx.exhaust_label,
                redact_url_for_display(ctx.url)
            )
        })?;
        Ok(ControlledJsonOutcome::Value(val))
    }
}
