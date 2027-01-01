use super::super::circuit_breaker::circuit_breaker_target_key;
use super::super::metrics::{send_measured_deferred, IntegrationTarget, PendingMeasurement};
use super::super::request::CancelSignal;
use super::super::response::{drain_and_discard, MAX_DRAIN_BYTES};
use super::backoff::{compute_backoff_delay, parse_retry_after, resolve_retry_delay};
use super::policy::{
    is_outbound_policy_error, is_retryable_reqwest_error, is_retryable_status, ResiliencePolicy,
    RetryPolicy, RetrySendError,
};
use crate::integrations::IntegrationDispatcher;
use chrono::Utc;
use reqwest::{RequestBuilder, Response};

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
                tracing::debug!(
                    target = ?target,
                    status = resp.status().as_u16(),
                    attempt,
                    max_attempts,
                    delay_ms = %delay.as_millis(),
                    "外部 HTTP 请求返回可重试状态码，退避重试"
                );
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
                tracing::debug!(
                    target = ?target,
                    attempt,
                    max_attempts,
                    delay_ms = %delay.as_millis(),
                    error = %err,
                    "外部 HTTP 请求传输失败，退避重试"
                );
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
        .map_err(|retry_after| {
            tracing::warn!(
                target = ?target,
                retry_after_ms = %retry_after.as_millis(),
                "外部集成熔断器开启，已短路请求"
            );
            RetrySendError::CircuitOpen { retry_after }
        })?;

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

                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(RetrySendError::Cancelled),
                    _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => {}
                }
                let delay =
                    retry_after.unwrap_or_else(|| compute_backoff_delay(policy.retry, attempt));
                tracing::debug!(
                    target = ?target,
                    status = status.as_u16(),
                    attempt,
                    max_attempts,
                    delay_ms = %delay.as_millis(),
                    "外部集成请求返回可重试状态码，退避重试"
                );
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
            Err(err) => {
                if is_outbound_policy_error(&err) {
                    return Err(RetrySendError::Transport(err));
                }
                let can_retry = is_retryable_reqwest_error(&err)
                    && attempt < max_attempts
                    && dispatcher
                        .circuit_breakers
                        .is_open(target, &breaker_key)
                        .is_none();
                if !can_retry {
                    permit.record_failure(None);
                    return Err(RetrySendError::Transport(err));
                }
                let delay = compute_backoff_delay(policy.retry, attempt);
                tracing::debug!(
                    target = ?target,
                    attempt,
                    max_attempts,
                    delay_ms = %delay.as_millis(),
                    error = %err,
                    "外部集成请求网络异常，退避重试"
                );
                if !cancel.sleep_cancellable(delay).await {
                    return Err(RetrySendError::Cancelled);
                }
            }
        }
    }

    unreachable!("max_attempts is at least 1")
}
