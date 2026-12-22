use super::{
    compute_rate_limit_delay, drain_and_discard_response, format_google_api_hard_error,
    read_bounded_bytes, read_bounded_error_text, BoundedBodyError, MAX_GDRIVE_DRAIN_BYTES,
    MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
};
use crate::gdrive::{ControlledJsonOutcome, ControlledTokenOutcome, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Context, Result};
use rand::Rng;
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;

pub(in crate::gdrive) enum RetryResponseMode {
    /// Expect HTTP 200 OK and strictly parse JSON body.
    StrictJsonOk,
    /// Expect HTTP 200 OK and strictly parse JSON body without retrying after headers arrive.
    StrictJsonOkNoBodyRetry,
    /// Accept any 2xx status; genuinely empty body (204 or 0 bytes) falls back to `{}`.
    LenientJsonSuccess,
    /// Accept any 2xx status or HTTP 404 Not Found; drain bounded body and return `{}`.
    EmptyOrNotFoundSuccess,
}

pub(in crate::gdrive) enum RetryJsonBody<'a> {
    None,
    Static(&'a serde_json::Value),
    PerAttempt(&'a mut (dyn FnMut() -> serde_json::Value + Send)),
}

pub(in crate::gdrive) struct RetryRequestSpec<'a, 'b> {
    pub method: Method,
    pub url: &'a str,
    pub query: &'a [(&'a str, String)],
    pub json_body: RetryJsonBody<'b>,
    pub max_attempts: u32,
    pub retry_transient: bool,
    pub max_retry_delay: Option<Duration>,
    pub response_mode: RetryResponseMode,
    pub exhaust_label: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

impl HubInner {
    /// Unified HTTP retry engine for all Google Drive, GCP IAM, and Org Group JSON requests.
    /// Handles per-account rate-slot pacing, 401 token refresh (`attempt < 2`), 429/403 rate-limit
    /// and 5xx exponential backoff with jitter, transport error retries, and interruptible aborts.
    pub(in crate::gdrive) async fn execute_json_request_with_retry(
        &self,
        acc: &GoogleAccount,
        spec: RetryRequestSpec<'_, '_>,
    ) -> Result<ControlledJsonOutcome> {
        Box::pin(self.execute_json_request_with_retry_inner(acc, spec)).await
    }

    async fn execute_json_request_with_retry_inner(
        &self,
        acc: &GoogleAccount,
        mut spec: RetryRequestSpec<'_, '_>,
    ) -> Result<ControlledJsonOutcome> {
        let client = self.get_client();
        let max_attempts = spec.max_attempts.max(1);
        let method_label = crate::metrics::normalize_http_method(spec.method.as_str());
        let mut last_retry_label: Option<String> = None;

        for attempt in 0..max_attempts {
            if let Some(ctx) = spec.abort_ctx {
                if let Some(reason) = ctx.check_aborted() {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            }
            if let Err(reason) = self
                .acquire_rate_slot_for_controlled(acc, spec.abort_ctx)
                .await
            {
                return Ok(ControlledJsonOutcome::Aborted(reason));
            }
            let token = match self
                .auth()
                .get_access_token_controlled(acc, false, spec.abort_ctx)
                .await?
            {
                ControlledTokenOutcome::Token(tok) => tok,
                ControlledTokenOutcome::Aborted(reason) => {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            };

            let mut req_builder = client
                .request(spec.method.clone(), spec.url)
                .bearer_auth(&token)
                .query(spec.query);
            match &mut spec.json_body {
                RetryJsonBody::None => {}
                RetryJsonBody::Static(body) => {
                    req_builder = req_builder.json(body);
                }
                RetryJsonBody::PerAttempt(build_body) => {
                    let body = build_body();
                    req_builder = req_builder.json(&body);
                }
            }
            let req_fut = req_builder.send();
            let res = if let Some(ctx) = spec.abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledJsonOutcome::Aborted(reason)),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    match spec.response_mode {
                        RetryResponseMode::StrictJsonOk if status == StatusCode::OK => {
                            let bytes = match read_bounded_bytes(
                                resp,
                                MAX_GDRIVE_JSON_RESPONSE_BYTES,
                                spec.abort_ctx,
                            )
                            .await
                            {
                                Ok(b) => b,
                                Err(BoundedBodyError::Aborted(reason)) => {
                                    return Ok(ControlledJsonOutcome::Aborted(reason));
                                }
                                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                    bail!(
                                        "{} {}（{}）",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    if attempt + 1 >= max_attempts {
                                        return Err(anyhow::Error::new(e).context(format!(
                                            "{} 读取响应体发生网络错误（{}）",
                                            spec.exhaust_label, spec.url
                                        )));
                                    }
                                    last_retry_label = Some("读取响应体失败".to_string());
                                    crate::metrics::record_gdrive_retry(method_label, "network");
                                    let dur =
                                        self.compute_backoff_duration(1000 * (attempt as u64 + 1));
                                    if let Some(reason) =
                                        self.sleep_retry_backoff(dur, spec.abort_ctx).await
                                    {
                                        return Ok(ControlledJsonOutcome::Aborted(reason));
                                    }
                                    continue;
                                }
                            };
                            match serde_json::from_slice::<serde_json::Value>(&bytes) {
                                Ok(json_val) => return Ok(ControlledJsonOutcome::Value(json_val)),
                                Err(e) if e.is_eof() => {
                                    if attempt + 1 >= max_attempts {
                                        return Err(anyhow::Error::new(e).context(format!(
                                            "{} JSON 响应被截断（意外到达末尾）（{}）",
                                            spec.exhaust_label, spec.url
                                        )));
                                    }
                                    last_retry_label = Some("JSON 响应被截断".to_string());
                                    crate::metrics::record_gdrive_retry(
                                        method_label,
                                        "truncated_json",
                                    );
                                    let dur =
                                        self.compute_backoff_duration(1000 * (attempt as u64 + 1));
                                    if let Some(reason) =
                                        self.sleep_retry_backoff(dur, spec.abort_ctx).await
                                    {
                                        return Ok(ControlledJsonOutcome::Aborted(reason));
                                    }
                                    continue;
                                }
                                Err(e) => {
                                    return Err(anyhow::Error::new(e).context(format!(
                                        "{} 返回无效 JSON 响应（{}）",
                                        spec.exhaust_label, spec.url
                                    )));
                                }
                            }
                        }
                        RetryResponseMode::StrictJsonOkNoBodyRetry if status == StatusCode::OK => {
                            let bytes = match read_bounded_bytes(
                                resp,
                                MAX_GDRIVE_JSON_RESPONSE_BYTES,
                                spec.abort_ctx,
                            )
                            .await
                            {
                                Ok(b) => b,
                                Err(BoundedBodyError::Aborted(reason)) => {
                                    return Ok(ControlledJsonOutcome::Aborted(reason));
                                }
                                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                    bail!(
                                        "{} {}（{}）",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    // Never re-send non-idempotent POST requests after 200 headers arrive.
                                    return Err(anyhow::Error::new(e).context(format!(
                                        "{} 读取响应体发生网络错误（{}）",
                                        spec.exhaust_label, spec.url
                                    )));
                                }
                            };
                            let val: serde_json::Value = serde_json::from_slice(&bytes)
                                .with_context(|| {
                                    format!(
                                        "{} 返回无效 JSON 响应（{}）",
                                        spec.exhaust_label, spec.url
                                    )
                                })?;
                            return Ok(ControlledJsonOutcome::Value(val));
                        }
                        RetryResponseMode::LenientJsonSuccess if status.is_success() => {
                            if status == StatusCode::NO_CONTENT {
                                if let Err(reason) = drain_and_discard_response(
                                    resp,
                                    MAX_GDRIVE_DRAIN_BYTES,
                                    spec.abort_ctx,
                                )
                                .await
                                {
                                    return Ok(ControlledJsonOutcome::Aborted(reason));
                                }
                                return Ok(ControlledJsonOutcome::Value(json!({})));
                            }
                            let bytes = match read_bounded_bytes(
                                resp,
                                MAX_GDRIVE_JSON_RESPONSE_BYTES,
                                spec.abort_ctx,
                            )
                            .await
                            {
                                Ok(b) => b,
                                Err(BoundedBodyError::Aborted(reason)) => {
                                    return Ok(ControlledJsonOutcome::Aborted(reason));
                                }
                                Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                                    bail!(
                                        "{} {}（{}）",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    // Do not re-send non-idempotent POST/PATCH writes after response headers arrive.
                                    return Err(anyhow::Error::new(e).context(format!(
                                        "{} 读取响应体发生网络错误（{}）",
                                        spec.exhaust_label, spec.url
                                    )));
                                }
                            };
                            if bytes.iter().all(|b| b.is_ascii_whitespace()) {
                                return Ok(ControlledJsonOutcome::Value(json!({})));
                            }
                            let val: serde_json::Value = serde_json::from_slice(&bytes)
                                .with_context(|| {
                                    format!(
                                        "{} 返回无效 JSON 响应（{}）",
                                        spec.exhaust_label, spec.url
                                    )
                                })?;
                            return Ok(ControlledJsonOutcome::Value(val));
                        }
                        RetryResponseMode::EmptyOrNotFoundSuccess
                            if status.is_success() || status == StatusCode::NOT_FOUND =>
                        {
                            if let Err(reason) = drain_and_discard_response(
                                resp,
                                MAX_GDRIVE_DRAIN_BYTES,
                                spec.abort_ctx,
                            )
                            .await
                            {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                            return Ok(ControlledJsonOutcome::Value(json!({})));
                        }
                        _ => {}
                    }

                    let retry_after = self.parse_retry_after_headers(resp.headers());
                    let err_text = match read_bounded_error_text(
                        resp,
                        MAX_GDRIVE_ERROR_BODY_BYTES,
                        spec.abort_ctx,
                    )
                    .await
                    {
                        Ok(t) => t,
                        Err(reason) => return Ok(ControlledJsonOutcome::Aborted(reason)),
                    };
                    let max_401_attempt = if spec.retry_transient { 2 } else { 1 };
                    if status == StatusCode::UNAUTHORIZED
                        && attempt < max_401_attempt
                        && attempt + 1 < max_attempts
                    {
                        crate::metrics::record_gdrive_retry(method_label, "401");
                        match self
                            .auth()
                            .get_access_token_controlled(acc, true, spec.abort_ctx)
                            .await
                        {
                            Ok(ControlledTokenOutcome::Token(_)) => {}
                            Ok(ControlledTokenOutcome::Aborted(reason)) => {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                            Err(refresh_err) => {
                                tracing::warn!(
                                    account_id = %acc.id,
                                    method = method_label,
                                    url = %spec.url,
                                    error = %refresh_err,
                                    "Token refresh failed after HTTP 401 during {}",
                                    spec.exhaust_label
                                );
                                return Err(refresh_err.context(format!(
                                    "{} 刷新 OAuth 令牌失败（{}）",
                                    spec.exhaust_label, spec.url
                                )));
                            }
                        }
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        if let Some(ra) = retry_after {
                            self.apply_retry_after_cooldown(&acc.id, ra);
                        }
                        if !spec.retry_transient {
                            bail!(
                                "{}",
                                format_google_api_hard_error(spec.url, status.as_u16(), &err_text)
                            );
                        }
                        let reason = if status == StatusCode::TOO_MANY_REQUESTS {
                            last_retry_label = Some("HTTP 429".to_string());
                            "429"
                        } else {
                            last_retry_label = Some("HTTP 403 rateLimitExceeded".to_string());
                            "403_rate_limit"
                        };
                        crate::metrics::record_gdrive_retry(method_label, reason);
                        if attempt + 1 < max_attempts {
                            let jitter = rand::thread_rng().gen_range(200..850);
                            let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                            let local_dur = self.compute_backoff_duration(backoff_ms);
                            let dur = compute_rate_limit_delay(local_dur, retry_after);
                            if spec.max_retry_delay.is_some_and(|cap| dur > cap) {
                                bail!(
                                    "{}",
                                    format_google_api_hard_error(
                                        spec.url,
                                        status.as_u16(),
                                        &err_text
                                    )
                                );
                            }
                            if let Some(reason) =
                                self.sleep_retry_backoff(dur, spec.abort_ctx).await
                            {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        }
                        continue;
                    }
                    if status.is_server_error() {
                        if !spec.retry_transient {
                            bail!(
                                "{}",
                                format_google_api_hard_error(spec.url, status.as_u16(), &err_text)
                            );
                        }
                        last_retry_label = Some(format!("HTTP {}", status.as_u16()));
                        crate::metrics::record_gdrive_retry(method_label, "5xx");
                        if attempt + 1 < max_attempts {
                            let jitter = rand::thread_rng().gen_range(200..700);
                            let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                            let mut dur = self.compute_backoff_duration(backoff_ms);
                            if let Some(cap) = spec.max_retry_delay {
                                dur = dur.min(cap);
                            }
                            if let Some(reason) =
                                self.sleep_retry_backoff(dur, spec.abort_ctx).await
                            {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        }
                        continue;
                    }
                    // Hard permission / 404 Drive Not Found errors must fail loudly (circuit breaker safe).
                    tracing::warn!(
                        url = %spec.url,
                        status = status.as_u16(),
                        body_snippet = %crate::outbound::truncate_body_for_log(&err_text, 512),
                        "Google API returned hard error response"
                    );
                    bail!(
                        "{}",
                        format_google_api_hard_error(spec.url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if !spec.retry_transient || attempt + 1 >= max_attempts {
                        return Err(e.into());
                    }
                    crate::metrics::record_gdrive_retry(method_label, "network");
                    let mut dur = self.compute_backoff_duration(1000 * (attempt as u64 + 1));
                    if let Some(cap) = spec.max_retry_delay {
                        dur = dur.min(cap);
                    }
                    if let Some(reason) = self.sleep_retry_backoff(dur, spec.abort_ctx).await {
                        return Ok(ControlledJsonOutcome::Aborted(reason));
                    }
                }
            }
        }
        if let Some(label) = last_retry_label {
            bail!(
                "{} 超过最大重试次数 ({})（{}）",
                spec.exhaust_label,
                label,
                spec.url
            )
        }
        bail!("{} 超过最大重试次数（{}）", spec.exhaust_label, spec.url)
    }
}
