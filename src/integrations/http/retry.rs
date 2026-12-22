use super::circuit_breaker::{circuit_breaker_target_key, CircuitBreakerPolicy};
use super::metrics::{send_measured_deferred, IntegrationTarget, PendingMeasurement};
use super::request::CancelSignal;
use super::response::{drain_and_discard, MAX_DRAIN_BYTES};
use crate::integrations::IntegrationDispatcher;
use chrono::{DateTime, Utc};
use rand::Rng;
use reqwest::header::HeaderMap;
use reqwest::{RequestBuilder, Response, StatusCode};
use std::time::Duration;

pub(in crate::integrations) fn parse_retry_after(
    headers: &HeaderMap,
    now: DateTime<Utc>,
) -> Option<Duration> {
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

#[derive(Debug, Clone, Copy)]
pub(in crate::integrations) struct RetryPolicy {
    pub(in crate::integrations) max_attempts: usize,
    pub(in crate::integrations) base_delay: Duration,
    pub(in crate::integrations) max_delay: Duration,
    pub(in crate::integrations) max_retry_after: Duration,
}

impl RetryPolicy {
    pub(in crate::integrations) const fn no_retry() -> Self {
        Self {
            max_attempts: 1,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::ZERO,
        }
    }

    pub(in crate::integrations) const fn outbound_default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(200),
            max_delay: Duration::from_secs(2),
            max_retry_after: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::integrations) struct ResiliencePolicy {
    pub(in crate::integrations) retry: RetryPolicy,
    pub(in crate::integrations) breaker: CircuitBreakerPolicy,
}

impl ResiliencePolicy {
    pub(in crate::integrations) const fn rclone_default() -> Self {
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

    pub(in crate::integrations) const fn moviepilot_retry() -> Self {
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

    pub(in crate::integrations) const fn moviepilot_fallback() -> Self {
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

#[derive(Debug)]
pub(in crate::integrations) enum RetrySendError {
    Transport(reqwest::Error),
    CircuitOpen { retry_after: Duration },
    Cancelled,
}

pub(in crate::integrations) fn is_retryable_status(status: StatusCode) -> bool {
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

pub(in crate::integrations) fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    if err.is_redirect() || is_outbound_policy_error(err) {
        return false;
    }
    err.is_timeout() || err.is_connect() || err.is_request()
}

pub(in crate::integrations) fn compute_backoff_delay(
    policy: RetryPolicy,
    attempt: usize,
) -> Duration {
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

pub(in crate::integrations) fn resolve_retry_delay(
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

pub(in crate::integrations) async fn send_measured_bounded_retry<F>(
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

pub(in crate::integrations) async fn send_measured_with_retry<F>(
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

    let max_attempts = if permit.is_half_open() {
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
