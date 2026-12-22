use super::{
    AbortReason, ControlledJsonOutcome, ControlledTokenOutcome, GoogleDriveHub, RequestAbortCtx,
};
use crate::models::GoogleAccount;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use rand::Rng;
use reqwest::header::HeaderMap;
use reqwest::{Method, Response, StatusCode};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in crate::gdrive) const DEFAULT_MAX_RETRY_AFTER: Duration = Duration::from_secs(300);
pub(in crate::gdrive) const MAX_GDRIVE_JSON_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub(in crate::gdrive) const MAX_GDRIVE_ERROR_BODY_BYTES: usize = 64 * 1024;
pub(in crate::gdrive) const MAX_GDRIVE_DRAIN_BYTES: usize = 64 * 1024;

pub(in crate::gdrive) enum BoundedBodyError {
    Aborted(AbortReason),
    TooLarge {
        max_bytes: usize,
        actual: Option<u64>,
    },
    Transport(reqwest::Error),
}

impl BoundedBodyError {
    pub(in crate::gdrive) fn format_too_large(max_bytes: usize, actual: Option<u64>) -> String {
        match actual {
            Some(len) => format!(
                "response body content-length {} exceeds {} byte limit",
                len, max_bytes
            ),
            None => format!("response body exceeds {} byte limit", max_bytes),
        }
    }
}

pub(in crate::gdrive) async fn read_bounded_bytes(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<Vec<u8>, BoundedBodyError> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(BoundedBodyError::Aborted(reason));
        }
    }
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(BoundedBodyError::TooLarge {
                max_bytes,
                actual: Some(len),
            });
        }
    }
    let cap = resp
        .content_length()
        .map(|len| (len as usize).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    loop {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(BoundedBodyError::Aborted(reason)),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > max_bytes {
                    return Err(BoundedBodyError::TooLarge {
                        max_bytes,
                        actual: None,
                    });
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => return Err(BoundedBodyError::Transport(e.without_url())),
        }
    }
    Ok(buf)
}

pub(in crate::gdrive) async fn read_bounded_error_text(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<String, AbortReason> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(reason);
        }
    }
    let cap = resp
        .content_length()
        .map(|len| (len as usize).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while buf.len() < max_bytes {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(reason),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                let remaining = max_bytes - buf.len();
                if chunk.len() <= remaining {
                    buf.extend_from_slice(&chunk);
                } else {
                    buf.extend_from_slice(&chunk[..remaining]);
                    break;
                }
            }
            _ => break,
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(in crate::gdrive) async fn drain_and_discard_response(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<(), AbortReason> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(reason);
        }
    }
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Ok(());
    }
    let mut drained = 0usize;
    while drained < max_bytes {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(reason),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                drained = drained.saturating_add(chunk.len());
            }
            _ => break,
        }
    }
    Ok(())
}

pub(in crate::gdrive) fn parse_retry_after_at(
    raw: &str,
    now: DateTime<Utc>,
    max_cap: Duration,
) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(max_cap));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let delta = dt.with_timezone(&Utc).signed_duration_since(now);
        let dur = delta.to_std().unwrap_or(Duration::ZERO);
        return Some(dur.min(max_cap));
    }
    None
}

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

pub(in crate::gdrive) struct UnrestrictedPostOptions<'a> {
    pub max_attempts: u32,
    pub retry_transient: bool,
    pub max_retry_delay: Option<Duration>,
    pub response_mode: RetryResponseMode,
    pub exhaust_label: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

impl GoogleDriveHub {
    fn effective_rate_interval(&self, acc: &GoogleAccount) -> Duration {
        let default_qps = f64::from_bits(self.inner.qps_limit.load(Ordering::Acquire));
        let qps = acc.qps_limit.unwrap_or(default_qps).clamp(0.2, 500.0);
        Duration::from_secs_f64(1.0 / qps)
    }

    pub(in crate::gdrive) async fn acquire_rate_slot_for(&self, acc: &GoogleAccount) {
        let _ = self.acquire_rate_slot_for_controlled(acc, None).await;
    }

    pub(in crate::gdrive) async fn acquire_rate_slot_for_controlled(
        &self,
        acc: &GoogleAccount,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> std::result::Result<(), AbortReason> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Err(reason);
            }
        }
        let wait_started = Instant::now();
        let pacer = {
            let mut slots = self.inner.account_slots.lock();
            slots
                .entry(acc.id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(Instant::now())))
                .clone()
        };

        let mut next_slot = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => {
                    crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                    return Err(reason);
                }
                guard = pacer.lock() => guard,
            }
        } else {
            pacer.lock().await
        };

        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                return Err(reason);
            }
        }

        let min_interval = self.effective_rate_interval(acc);
        let now = Instant::now();
        let wait = next_slot.saturating_duration_since(now).min(min_interval);
        let (finished_at, next_interval) = if !wait.is_zero() {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.sleep_interruptible(wait).await {
                    crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                    return Err(reason);
                }
            } else {
                tokio::time::sleep(wait).await;
            }
            // Re-read live qps_limit after sleep so a concurrent reconfigure applies immediately.
            (Instant::now(), self.effective_rate_interval(acc))
        } else {
            (now, min_interval)
        };

        *next_slot = finished_at + next_interval;
        drop(next_slot);
        crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
        Ok(())
    }

    pub(in crate::gdrive) fn compute_backoff_duration(&self, default_ms: u64) -> Duration {
        if let Some(override_ms) = *self.inner.retry_backoff_override_ms.read() {
            return Duration::from_millis(override_ms);
        }
        Duration::from_millis(default_ms)
    }

    pub(in crate::gdrive) fn parse_retry_after_headers(
        &self,
        headers: &HeaderMap,
    ) -> Option<Duration> {
        let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
        parse_retry_after_at(raw, Utc::now(), self.retry_after_cap())
    }

    pub(in crate::gdrive) fn compute_rate_limit_delay(
        local_backoff: Duration,
        retry_after: Option<Duration>,
    ) -> Duration {
        retry_after.map_or(local_backoff, |ra| local_backoff.max(ra))
    }

    pub(in crate::gdrive) async fn sleep_retry_backoff(
        &self,
        dur: Duration,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Option<AbortReason> {
        if dur.is_zero() {
            return abort_ctx.and_then(|ctx| ctx.check_aborted());
        }
        if let Some(ctx) = abort_ctx {
            ctx.sleep_interruptible(dur).await
        } else {
            tokio::time::sleep(dur).await;
            None
        }
    }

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
                                        "{} {} for {}",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    if attempt + 1 >= max_attempts {
                                        return Err(anyhow::Error::new(e).context(format!(
                                            "{} response body read network error for {}",
                                            spec.exhaust_label, spec.url
                                        )));
                                    }
                                    last_retry_label = Some("body read error".to_string());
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
                                            "{} truncated JSON response (unexpected EOF) for {}",
                                            spec.exhaust_label, spec.url
                                        )));
                                    }
                                    last_retry_label = Some("truncated JSON".to_string());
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
                                        "{} invalid JSON response for {}",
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
                                        "{} {} for {}",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    // Never re-send non-idempotent POST requests after 200 headers arrive.
                                    return Err(anyhow::Error::new(e).context(format!(
                                        "{} response body read network error for {}",
                                        spec.exhaust_label, spec.url
                                    )));
                                }
                            };
                            let val: serde_json::Value = serde_json::from_slice(&bytes)
                                .with_context(|| {
                                    format!(
                                        "{} invalid JSON response for {}",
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
                                        "{} {} for {}",
                                        spec.exhaust_label,
                                        BoundedBodyError::format_too_large(max_bytes, actual),
                                        spec.url
                                    );
                                }
                                Err(BoundedBodyError::Transport(e)) => {
                                    // Do not re-send non-idempotent POST/PATCH writes after response headers arrive.
                                    return Err(anyhow::Error::new(e).context(format!(
                                        "{} response body read network error for {}",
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
                                        "{} invalid JSON response for {}",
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
                                    "{} OAuth token refresh failed for {}",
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
                                Self::format_google_api_hard_error(
                                    spec.url,
                                    status.as_u16(),
                                    &err_text
                                )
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
                            let dur = Self::compute_rate_limit_delay(local_dur, retry_after);
                            if spec.max_retry_delay.is_some_and(|cap| dur > cap) {
                                bail!(
                                    "{}",
                                    Self::format_google_api_hard_error(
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
                                Self::format_google_api_hard_error(
                                    spec.url,
                                    status.as_u16(),
                                    &err_text
                                )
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
                        Self::format_google_api_hard_error(spec.url, status.as_u16(), &err_text)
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
                "{} max retries exceeded ({}) for {}",
                spec.exhaust_label,
                label,
                spec.url
            )
        }
        bail!(
            "{} max retries exceeded for {}",
            spec.exhaust_label,
            spec.url
        )
    }

    pub(in crate::gdrive) async fn get_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<serde_json::Value> {
        match self
            .get_json_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => bail!("Google API request aborted for {}", url),
        }
    }

    pub(in crate::gdrive) async fn get_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::GET,
                url,
                query,
                json_body: RetryJsonBody::None,
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::StrictJsonOk,
                exhaust_label: "Google API",
                abort_ctx,
            },
        )
        .await
    }

    /// Guarded PATCH helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    /// Strictly refuses execution when `acc.read_only_lock` is enabled.
    pub(in crate::gdrive) async fn patch_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .patch_json_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google Drive PATCH request aborted for {}", url)
            }
        }
    }

    pub(in crate::gdrive) async fn patch_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或移动文件。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::PATCH,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google Drive PATCH",
                abort_ctx,
            },
        )
        .await
    }

    fn ensure_drive_write_allowed(&self, acc: &GoogleAccount, url: &str) -> Result<()> {
        // Drive read-only lock only guards Google Drive write endpoints; never block GCP IAM or Org Group APIs.
        if acc.read_only_lock && url.starts_with(&self.api_url("/drive/")) {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或修改权限。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        Ok(())
    }

    /// Read-lock-exempt POST helper for non-mutating Drive endpoints such as watch subscriptions
    /// (`/drive/v3/changes/watch` and `/drive/v3/channels/stop`).
    pub(in crate::gdrive) async fn post_json_unrestricted_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        json_body: RetryJsonBody<'_>,
        opts: UnrestrictedPostOptions<'_>,
    ) -> Result<serde_json::Value> {
        let exhaust_label = opts.exhaust_label;
        match self
            .execute_json_request_with_retry(
                acc,
                RetryRequestSpec {
                    method: Method::POST,
                    url,
                    query,
                    json_body,
                    max_attempts: opts.max_attempts,
                    retry_transient: opts.retry_transient,
                    max_retry_delay: opts.max_retry_delay,
                    response_mode: opts.response_mode,
                    exhaust_label,
                    abort_ctx: opts.abort_ctx,
                },
            )
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("{} request aborted for {}", exhaust_label, url)
            }
        }
    }

    /// Guarded POST helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    pub(in crate::gdrive) async fn post_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .post_json_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API POST request aborted for {}", url)
            }
        }
    }

    pub(in crate::gdrive) async fn post_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.ensure_drive_write_allowed(acc, url)?;
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::POST,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google API POST",
                abort_ctx,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn patch_json_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .patch_json_generic_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API PATCH request aborted for {}", url)
            }
        }
    }

    pub(in crate::gdrive) async fn patch_json_generic_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.ensure_drive_write_allowed(acc, url)?;
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::PATCH,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 6,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google API PATCH",
                abort_ctx,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn delete_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<()> {
        match self
            .delete_generic_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(_) => Ok(()),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API DELETE request aborted for {}", url)
            }
        }
    }

    pub(in crate::gdrive) async fn delete_generic_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.ensure_drive_write_allowed(acc, url)?;
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::DELETE,
                url,
                query,
                json_body: RetryJsonBody::None,
                max_attempts: 6,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::EmptyOrNotFoundSuccess,
                exhaust_label: "Google API DELETE",
                abort_ctx,
            },
        )
        .await
    }

    pub(in crate::gdrive) fn extract_google_api_error_summary(err_text: &str) -> Option<String> {
        let trimmed = err_text.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let err_obj = val.get("error").unwrap_or(&val);
            let reason = err_obj
                .get("errors")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|first| first.get("reason"))
                .and_then(|v| v.as_str())
                .or_else(|| err_obj.get("status").and_then(|v| v.as_str()))
                .or_else(|| val.get("error").and_then(|v| v.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let message = err_obj
                .get("message")
                .and_then(|v| v.as_str())
                .or_else(|| val.get("error_description").and_then(|v| v.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            return match (reason, message) {
                (Some(r), Some(m)) if !m.contains(r) => {
                    let short_m: String = m.chars().take(120).collect();
                    Some(format!("{} ({})", short_m, r))
                }
                (Some(_), Some(m)) => Some(m.chars().take(140).collect()),
                (Some(r), None) => Some(r.to_string()),
                (None, Some(m)) => Some(m.chars().take(140).collect()),
                (None, None) => None,
            };
        }
        if trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('<') {
            return None;
        }
        let compact: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        if compact.is_empty() {
            None
        } else {
            Some(compact.chars().take(140).collect())
        }
    }

    pub fn format_google_api_hard_error(url: &str, status: u16, err_text: &str) -> String {
        let low = err_text.to_ascii_lowercase();
        let is_gcp = url.contains("cloudresourcemanager.googleapis.com")
            || url.contains("iam.googleapis.com")
            || url.contains("serviceusage.googleapis.com");
        let is_org_group = url.contains("admin.googleapis.com")
            || url.contains("cloudidentity.googleapis.com")
            || url.contains("googleapis.com/groups/");

        if low.contains("access_token_scope_insufficient")
            || low.contains("insufficient authentication scopes")
        {
            if is_gcp {
                return "所选 OAuth 账号缺少 GCP 自动建号权限 (cloud-platform)。请点击右上角「+ 授权 GCP 建号账号」，完成带 cloud-platform 范围的 OAuth 授权后再试。".to_string();
            }
            if is_org_group {
                return "所选 OAuth 账号缺少域名组织群组管理权限。请点击右上角「+ 授权域名群组管理员」重新授权后再试。".to_string();
            }
            if url.contains("/permissions") {
                return "所选共享盘管理员账号缺少 Google Drive 完整读写权限 (drive)，请点击「+ 授权共享盘管理员」重新授权。".to_string();
            }
        }

        if low.contains("service_disabled") || low.contains("accessnotconfigured") {
            let activation_url = err_text
                .split_whitespace()
                .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ')' | '(')))
                .find(|w| {
                    w.starts_with("https://console.developers.google.com/")
                        || w.starts_with("https://console.cloud.google.com/")
                });
            if let Some(link) = activation_url {
                return format!(
                    "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：{}",
                    link
                );
            }
            return "OAuth 客户端所属 GCP 项目尚未启用所需的 Google Cloud API（Cloud Resource Manager / IAM / Service Usage），请先在 Google Cloud 控制台启用后重试。".to_string();
        }

        if low.contains("cannotshareteamdrivewithnongoogleaccounts")
            || low.contains("cannot share a shared drive with non google accounts")
        {
            return "Google 云端找不到该账号/SA（可能已在 Google Cloud 中被永久删除），无法加入共享盘；建议在账号列表执行「检测无效账号」并清理。".to_string();
        }

        let api_label = if is_gcp {
            "Google Cloud API"
        } else if is_org_group {
            "Google Admin/Group API"
        } else {
            "Google Drive API"
        };
        match Self::extract_google_api_error_summary(err_text) {
            Some(summary) => format!("{} 返回错误 (HTTP {})：{}", api_label, status, summary),
            None => format!("{} 返回错误 (HTTP {})", api_label, status),
        }
    }
}
