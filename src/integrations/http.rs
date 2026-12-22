use super::IntegrationDispatcher;
use crate::job_control::JobControl;
use crate::metrics::record_integration_request;
use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rand::Rng;
use reqwest::header::HeaderMap;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const MAX_CONTROL_RESPONSE_BYTES: usize = 256 * 1024;
pub(super) const MAX_WORKFLOW_RESPONSE_BYTES: usize = 1024 * 1024;
pub(super) const MAX_JSON_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_DRAIN_BYTES: usize = 64 * 1024;
pub(super) const CIRCUIT_BREAKER_MAX_ENTRIES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum IntegrationTarget {
    Emby,
    Rclone,
    Alist,
    Webhook,
    Telegram,
    Wechat,
    CustomNotify,
    Tmdb,
    MoviePilot,
    WorkflowHttp,
    MountProbe,
}

impl IntegrationTarget {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Emby => "emby",
            Self::Rclone => "rclone",
            Self::Alist => "alist",
            Self::Webhook => "webhook",
            Self::Telegram => "telegram",
            Self::Wechat => "wechat",
            Self::CustomNotify => "custom_notify",
            Self::Tmdb => "tmdb",
            Self::MoviePilot => "moviepilot",
            Self::WorkflowHttp => "workflow_http",
            Self::MountProbe => "mount_probe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IntegrationOutcome {
    Success,
    Http4xx,
    Http5xx,
    Timeout,
    Network,
    AppError,
    PolicyBlocked,
    Aborted,
}

impl IntegrationOutcome {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Http4xx => "http_4xx",
            Self::Http5xx => "http_5xx",
            Self::Timeout => "timeout",
            Self::Network => "network",
            Self::AppError => "app_error",
            Self::PolicyBlocked => "policy_blocked",
            Self::Aborted => "aborted",
        }
    }
}

#[derive(Debug)]
pub(super) struct PendingMeasurement {
    target: IntegrationTarget,
    started: Instant,
    recorded: bool,
}

impl PendingMeasurement {
    pub(super) fn record(mut self, outcome: IntegrationOutcome) {
        if !self.recorded {
            self.recorded = true;
            record_integration_request(
                self.target.as_str(),
                outcome.as_str(),
                self.started.elapsed(),
            );
        }
    }
}

impl Drop for PendingMeasurement {
    fn drop(&mut self) {
        if !self.recorded {
            self.recorded = true;
            record_integration_request(
                self.target.as_str(),
                IntegrationOutcome::Aborted.as_str(),
                self.started.elapsed(),
            );
        }
    }
}

fn classify_http_status(status: StatusCode) -> IntegrationOutcome {
    if status.is_success() {
        IntegrationOutcome::Success
    } else if status.is_client_error() {
        IntegrationOutcome::Http4xx
    } else if status.is_server_error() {
        IntegrationOutcome::Http5xx
    } else {
        IntegrationOutcome::AppError
    }
}

pub(super) fn classify_reqwest_error(err: &reqwest::Error) -> IntegrationOutcome {
    if err.is_timeout() {
        IntegrationOutcome::Timeout
    } else {
        IntegrationOutcome::Network
    }
}

pub(super) fn outcome_for_body_error(err: &anyhow::Error) -> IntegrationOutcome {
    if let Some(req_err) = err.downcast_ref::<reqwest::Error>() {
        classify_reqwest_error(req_err)
    } else {
        IntegrationOutcome::AppError
    }
}

pub(super) fn validate_target_url(
    dispatcher: &IntegrationDispatcher,
    target: IntegrationTarget,
    raw_url: &str,
) -> Result<url::Url> {
    dispatcher.validate_outbound_url(raw_url).inspect_err(|_| {
        record_integration_request(
            target.as_str(),
            IntegrationOutcome::PolicyBlocked.as_str(),
            Duration::ZERO,
        );
    })
}

pub(super) async fn send_measured_deferred(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<(Response, Option<PendingMeasurement>), reqwest::Error> {
    let pending = PendingMeasurement {
        target,
        started: Instant::now(),
        recorded: false,
    };
    match req.send().await {
        Ok(resp) => {
            let defer_status = resp.status().is_success()
                || (target == IntegrationTarget::MountProbe && resp.status().is_redirection());
            if defer_status {
                Ok((resp, Some(pending)))
            } else {
                let outcome = classify_http_status(resp.status());
                pending.record(outcome);
                Ok((resp, None))
            }
        }
        Err(err) => {
            let outcome = classify_reqwest_error(&err);
            pending.record(outcome);
            Err(err)
        }
    }
}

pub(super) async fn send_measured(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<Response, reqwest::Error> {
    let (resp, pending) = send_measured_deferred(target, req).await?;
    if let Some(p) = pending {
        p.record(IntegrationOutcome::Success);
    }
    Ok(resp)
}

pub(super) fn normalize_base_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub(super) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        normalize_base_url(base),
        path.trim().trim_start_matches('/')
    )
}

pub(super) fn attach_custom_headers(
    mut req: RequestBuilder,
    headers: &HashMap<String, String>,
) -> RequestBuilder {
    for (k, v) in headers {
        if !k.trim().is_empty() {
            req = req.header(k.trim(), v.trim());
        }
    }
    req
}

pub(super) fn clamp_timeout_secs(seconds: u64, min_secs: u64, max_secs: u64) -> Duration {
    Duration::from_secs(seconds.clamp(min_secs, max_secs))
}

pub(super) async fn read_bounded_text(
    mut resp: Response,
    max_bytes: usize,
) -> std::result::Result<String, reqwest::Error> {
    let cap = resp
        .content_length()
        .map(|len| (len as usize).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.without_url())? {
        if buf.len() >= max_bytes {
            break;
        }
        let remaining = max_bytes - buf.len();
        if chunk.len() <= remaining {
            buf.extend_from_slice(&chunk);
        } else {
            buf.extend_from_slice(&chunk[..remaining]);
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(super) async fn read_bounded_json<T: DeserializeOwned>(
    mut resp: Response,
    max_bytes: usize,
) -> Result<T> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            bail!(
                "response body content-length {} exceeds {} byte limit",
                len,
                max_bytes
            );
        }
    }
    let cap = resp
        .content_length()
        .map(|len| (len as usize).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.without_url())? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            bail!("response body exceeds {} byte limit", max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&buf)?)
}

pub(super) async fn drain_and_discard(mut resp: Response, max_bytes: usize) {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return;
    }
    let mut drained = 0usize;
    while drained < max_bytes {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                drained = drained.saturating_add(chunk.len());
            }
            _ => break,
        }
    }
}

pub(super) struct CancelSignal<'a> {
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    job_ctrl: Option<&'a JobControl>,
}

impl<'a> CancelSignal<'a> {
    pub(super) fn from_dispatcher(
        dispatcher: &IntegrationDispatcher,
        job_ctrl: Option<&'a JobControl>,
    ) -> Self {
        Self {
            shutdown_rx: dispatcher.shutdown_rx(),
            job_ctrl,
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        *self.shutdown_rx.borrow() || self.job_ctrl.is_some_and(|c| c.is_cancelled())
    }

    pub(super) async fn cancelled(&mut self) {
        if self.is_cancelled() {
            return;
        }
        let shutdown_fut = async {
            if self.shutdown_rx.wait_for(|v| *v).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        if let Some(ctrl) = self.job_ctrl {
            tokio::select! {
                biased;
                _ = ctrl.cancelled() => {}
                _ = shutdown_fut => {}
            }
        } else {
            shutdown_fut.await;
        }
    }

    pub(super) async fn sleep_cancellable(&mut self, dur: Duration) -> bool {
        if self.is_cancelled() {
            return false;
        }
        if dur.is_zero() {
            return true;
        }
        tokio::select! {
            biased;
            _ = self.cancelled() => false,
            _ = tokio::time::sleep(dur) => !self.is_cancelled(),
        }
    }
}

pub(super) fn parse_retry_after(headers: &HeaderMap, now: DateTime<Utc>) -> Option<Duration> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let delta = dt.with_timezone(&Utc).signed_duration_since(now);
        return Some(delta.to_std().unwrap_or(Duration::ZERO));
    }
    None
}

pub(super) fn circuit_breaker_target_key(raw_url: &str) -> String {
    if let Ok(parsed) = url::Url::parse(raw_url.trim()) {
        let scheme = parsed.scheme().to_ascii_lowercase();
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        if !host.is_empty() {
            let path = parsed.path().trim_end_matches('/');
            return match parsed.port() {
                Some(port) => format!("{}://{}:{}{}", scheme, host, port, path),
                None => format!("{}://{}{}", scheme, host, path),
            };
        }
    }
    normalize_base_url(raw_url).to_ascii_lowercase()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RetryPolicy {
    pub(super) max_attempts: usize,
    pub(super) base_delay: Duration,
    pub(super) max_delay: Duration,
    pub(super) max_retry_after: Duration,
}

impl RetryPolicy {
    pub(super) const fn no_retry() -> Self {
        Self {
            max_attempts: 1,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::ZERO,
        }
    }

    pub(super) const fn outbound_default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(200),
            max_delay: Duration::from_secs(2),
            max_retry_after: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CircuitBreakerPolicy {
    pub(super) failure_threshold: u32,
    pub(super) base_cooldown: Duration,
    pub(super) max_cooldown: Duration,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ResiliencePolicy {
    pub(super) retry: RetryPolicy,
    pub(super) breaker: CircuitBreakerPolicy,
}

impl ResiliencePolicy {
    pub(super) const fn rclone_default() -> Self {
        Self {
            retry: RetryPolicy {
                max_attempts: 3,
                base_delay: Duration::from_millis(200),
                max_delay: Duration::from_secs(2),
                max_retry_after: Duration::from_secs(10),
            },
            breaker: CircuitBreakerPolicy {
                failure_threshold: 3,
                base_cooldown: Duration::from_secs(15),
                max_cooldown: Duration::from_secs(60),
            },
        }
    }

    pub(super) const fn moviepilot_retry() -> Self {
        Self {
            retry: RetryPolicy {
                max_attempts: 3,
                base_delay: Duration::from_millis(200),
                max_delay: Duration::from_secs(2),
                max_retry_after: Duration::from_secs(10),
            },
            breaker: CircuitBreakerPolicy {
                failure_threshold: 3,
                base_cooldown: Duration::from_secs(15),
                max_cooldown: Duration::from_secs(60),
            },
        }
    }

    pub(super) const fn moviepilot_fallback() -> Self {
        Self {
            retry: RetryPolicy::no_retry(),
            breaker: CircuitBreakerPolicy {
                failure_threshold: 3,
                base_cooldown: Duration::from_secs(15),
                max_cooldown: Duration::from_secs(60),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CircuitKey {
    target: IntegrationTarget,
    host: String,
}

#[derive(Debug, Clone)]
enum CircuitState {
    Closed {
        consecutive_failures: u32,
    },
    Open {
        opened_at: Instant,
        cooldown: Duration,
    },
    HalfOpen {
        probe_in_flight: bool,
    },
}

#[derive(Debug, Clone)]
struct CircuitEntry {
    state: CircuitState,
    updated_at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct CircuitBreakerRegistry {
    entries: Mutex<HashMap<CircuitKey, CircuitEntry>>,
}

pub(super) struct CircuitPermit {
    registry: Arc<CircuitBreakerRegistry>,
    key: CircuitKey,
    policy: CircuitBreakerPolicy,
    is_half_open: bool,
    resolved: bool,
}

impl CircuitPermit {
    pub(super) fn record_success(mut self) {
        self.resolved = true;
        self.registry.record_success(&self.key);
    }

    pub(super) fn record_reachable(mut self) {
        self.resolved = true;
        if self.is_half_open {
            self.registry.record_success(&self.key);
        }
    }

    pub(super) fn record_failure(mut self, retry_after: Option<Duration>) {
        self.resolved = true;
        self.registry
            .record_failure(&self.key, self.policy, self.is_half_open, retry_after);
    }
}

impl Drop for CircuitPermit {
    fn drop(&mut self) {
        if !self.resolved && self.is_half_open {
            self.registry.release_half_open_probe(&self.key);
        }
    }
}

impl CircuitBreakerRegistry {
    pub(super) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn clear(&self) {
        self.entries.lock().clear();
    }

    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entries.lock().len()
    }

    fn evict_oldest_if_full(guard: &mut HashMap<CircuitKey, CircuitEntry>) {
        while guard.len() >= CIRCUIT_BREAKER_MAX_ENTRIES {
            let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, entry)| entry.updated_at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            guard.remove(&oldest_key);
        }
    }

    pub(super) fn is_open(&self, target: IntegrationTarget, host: &str) -> Option<Duration> {
        let key = CircuitKey {
            target,
            host: host.to_string(),
        };
        let guard = self.entries.lock();
        let entry = guard.get(&key)?;
        match entry.state {
            CircuitState::Closed { .. } => None,
            CircuitState::Open {
                opened_at,
                cooldown,
            } => cooldown.checked_sub(opened_at.elapsed()),
            CircuitState::HalfOpen { probe_in_flight } => {
                probe_in_flight.then_some(Duration::from_secs(1))
            }
        }
    }

    pub(super) fn acquire(
        self: &Arc<Self>,
        target: IntegrationTarget,
        host: &str,
        policy: CircuitBreakerPolicy,
    ) -> std::result::Result<CircuitPermit, Duration> {
        let key = CircuitKey {
            target,
            host: host.to_string(),
        };
        let now = Instant::now();
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(&key) {
            match entry.state {
                CircuitState::Closed { .. } => {
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: false,
                        resolved: false,
                    });
                }
                CircuitState::Open {
                    opened_at,
                    cooldown,
                } => {
                    if let Some(remaining) = cooldown.checked_sub(opened_at.elapsed()) {
                        return Err(remaining);
                    }
                    entry.state = CircuitState::HalfOpen {
                        probe_in_flight: true,
                    };
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: true,
                        resolved: false,
                    });
                }
                CircuitState::HalfOpen { probe_in_flight } => {
                    if probe_in_flight {
                        return Err(Duration::from_secs(1));
                    }
                    entry.state = CircuitState::HalfOpen {
                        probe_in_flight: true,
                    };
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: true,
                        resolved: false,
                    });
                }
            }
        }

        Self::evict_oldest_if_full(&mut guard);
        guard.insert(
            key.clone(),
            CircuitEntry {
                state: CircuitState::Closed {
                    consecutive_failures: 0,
                },
                updated_at: now,
            },
        );
        Ok(CircuitPermit {
            registry: Arc::clone(self),
            key,
            policy,
            is_half_open: false,
            resolved: false,
        })
    }

    fn record_success(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            entry.state = CircuitState::Closed {
                consecutive_failures: 0,
            };
            entry.updated_at = Instant::now();
        }
    }

    fn record_failure(
        &self,
        key: &CircuitKey,
        policy: CircuitBreakerPolicy,
        is_half_open: bool,
        retry_after: Option<Duration>,
    ) {
        let now = Instant::now();
        let cooldown = retry_after
            .map(|ra| ra.max(policy.base_cooldown).min(policy.max_cooldown))
            .unwrap_or(policy.base_cooldown)
            .min(policy.max_cooldown);
        let threshold = policy.failure_threshold.max(1);

        let mut guard = self.entries.lock();
        if !guard.contains_key(key) {
            Self::evict_oldest_if_full(&mut guard);
        }
        let entry = guard.entry(key.clone()).or_insert(CircuitEntry {
            state: CircuitState::Closed {
                consecutive_failures: 0,
            },
            updated_at: now,
        });
        entry.updated_at = now;

        if is_half_open {
            entry.state = CircuitState::Open {
                opened_at: now,
                cooldown,
            };
            return;
        }

        match &mut entry.state {
            CircuitState::Closed {
                consecutive_failures,
            } => {
                *consecutive_failures = consecutive_failures.saturating_add(1);
                if *consecutive_failures >= threshold {
                    entry.state = CircuitState::Open {
                        opened_at: now,
                        cooldown,
                    };
                }
            }
            CircuitState::Open {
                opened_at,
                cooldown: cur_cd,
            } => {
                *opened_at = now;
                *cur_cd = (*cur_cd).max(cooldown).min(policy.max_cooldown);
            }
            CircuitState::HalfOpen { .. } => {
                entry.state = CircuitState::Open {
                    opened_at: now,
                    cooldown,
                };
            }
        }
    }

    fn release_half_open_probe(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            if matches!(
                entry.state,
                CircuitState::HalfOpen {
                    probe_in_flight: true
                }
            ) {
                entry.state = CircuitState::HalfOpen {
                    probe_in_flight: false,
                };
                entry.updated_at = Instant::now();
            }
        }
    }
}

#[derive(Debug)]
pub(super) enum RetrySendError {
    Transport(reqwest::Error),
    CircuitOpen { retry_after: Duration },
    Cancelled,
}

pub(super) fn is_retryable_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

fn is_outbound_policy_error(err: &reqwest::Error) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(source) = cur {
        let msg = source.to_string();
        if msg.contains("Outbound request blocked")
            || msg.contains("Outbound URL")
            || msg.contains("Proxy URL")
            || msg.contains("出站请求已拦截")
            || msg.contains("出站 URL")
            || msg.contains("代理 URL")
        {
            return true;
        }
        cur = source.source();
    }
    false
}

pub(super) fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    if err.is_redirect() || is_outbound_policy_error(err) {
        return false;
    }
    err.is_timeout() || err.is_connect() || err.is_request()
}

pub(super) fn compute_backoff_delay(policy: RetryPolicy, attempt: usize) -> Duration {
    if policy.base_delay.is_zero() {
        return Duration::ZERO;
    }
    let shift = attempt.saturating_sub(1).min(6) as u32;
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    let raw = policy
        .base_delay
        .saturating_mul(factor)
        .min(policy.max_delay);
    let jitter_pct: u64 = rand::thread_rng().gen_range(80..=120);
    let jittered_ms = (raw.as_millis() as u64).saturating_mul(jitter_pct) / 100;
    Duration::from_millis(jittered_ms).min(policy.max_delay)
}

pub(super) fn resolve_retry_delay(
    policy: RetryPolicy,
    attempt: usize,
    headers: Option<&HeaderMap>,
    now: DateTime<Utc>,
) -> Option<Duration> {
    if let Some(retry_after) = headers.and_then(|h| parse_retry_after(h, now)) {
        if retry_after > policy.max_retry_after {
            return None;
        }
        return Some(retry_after);
    }
    Some(compute_backoff_delay(policy, attempt))
}

pub(super) async fn send_measured_bounded_retry<F>(
    target: IntegrationTarget,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
    mut build_req: F,
) -> std::result::Result<(Response, Option<PendingMeasurement>), RetrySendError>
where
    F: FnMut() -> RequestBuilder,
{
    let max_attempts = policy.max_attempts.max(1);
    for attempt in 1..=max_attempts {
        if cancel.is_cancelled() {
            return Err(RetrySendError::Cancelled);
        }
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(RetrySendError::Cancelled),
            res = send_measured_deferred(target, build_req()) => res,
        };
        match send_res {
            Ok((resp, pending)) => {
                if !is_retryable_status(resp.status()) || attempt >= max_attempts {
                    return Ok((resp, pending));
                }
                let Some(delay) =
                    resolve_retry_delay(policy, attempt, Some(resp.headers()), Utc::now())
                else {
                    return Ok((resp, pending));
                };
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(RetrySendError::Cancelled),
                    _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => {}
                }
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
            Err(err) => {
                if !is_retryable_reqwest_error(&err) || attempt >= max_attempts {
                    return Err(RetrySendError::Transport(err));
                }
                let delay = compute_backoff_delay(policy, attempt);
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
        }
    }

    unreachable!("max_attempts is at least 1")
}

pub(super) async fn send_measured_with_retry<F>(
    dispatcher: &IntegrationDispatcher,
    target: IntegrationTarget,
    breaker_url: &str,
    policy: ResiliencePolicy,
    cancel: &mut CancelSignal<'_>,
    mut build_req: F,
) -> std::result::Result<(Response, Option<PendingMeasurement>), RetrySendError>
where
    F: FnMut() -> RequestBuilder,
{
    if cancel.is_cancelled() {
        return Err(RetrySendError::Cancelled);
    }
    let breaker_key = circuit_breaker_target_key(breaker_url);
    let permit = dispatcher
        .circuit_breakers
        .acquire(target, &breaker_key, policy.breaker)
        .map_err(|retry_after| RetrySendError::CircuitOpen { retry_after })?;

    let max_attempts = if permit.is_half_open {
        1
    } else {
        policy.retry.max_attempts.max(1)
    };
    for attempt in 1..=max_attempts {
        if cancel.is_cancelled() {
            return Err(RetrySendError::Cancelled);
        }
        let req = build_req();
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(RetrySendError::Cancelled),
            res = send_measured_deferred(target, req) => res,
        };

        match send_res {
            Ok((resp, pending)) => {
                let status = resp.status();
                if status.is_success() {
                    permit.record_success();
                    return Ok((resp, pending));
                }
                if !is_retryable_status(status) {
                    permit.record_reachable();
                    return Ok((resp, pending));
                }

                let retry_after = parse_retry_after(resp.headers(), Utc::now());
                let can_retry = attempt < max_attempts
                    && retry_after.is_none_or(|d| d <= policy.retry.max_retry_after)
                    && dispatcher
                        .circuit_breakers
                        .is_open(target, &breaker_key)
                        .is_none();
                if !can_retry {
                    permit.record_failure(retry_after);
                    return Ok((resp, pending));
                }

                drain_and_discard(resp, MAX_DRAIN_BYTES).await;
                let delay =
                    retry_after.unwrap_or_else(|| compute_backoff_delay(policy.retry, attempt));
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
            Err(err) => {
                let can_retry = attempt < max_attempts
                    && dispatcher
                        .circuit_breakers
                        .is_open(target, &breaker_key)
                        .is_none();
                if !can_retry {
                    permit.record_failure(None);
                    return Err(RetrySendError::Transport(err));
                }
                let delay = compute_backoff_delay(policy.retry, attempt);
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
        }
    }

    unreachable!("max_attempts is at least 1")
}
