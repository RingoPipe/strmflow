use super::super::circuit_breaker::CircuitBreakerPolicy;
use reqwest::StatusCode;
use std::time::Duration;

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

pub(super) fn is_outbound_policy_error(err: &reqwest::Error) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_retryable_status_classifies_429_and_5xx_only() {
        for status in [
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            assert!(is_retryable_status(status), "expected retryable: {status}");
        }

        for status in [
            StatusCode::OK,
            StatusCode::FOUND,
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
            StatusCode::REQUEST_TIMEOUT,
        ] {
            assert!(
                !is_retryable_status(status),
                "expected non-retryable: {status}"
            );
        }
    }

    #[test]
    fn policy_presets_have_expected_bounds() {
        let no_retry = RetryPolicy::no_retry();
        assert_eq!(no_retry.max_attempts, 1);
        assert_eq!(no_retry.base_delay, Duration::ZERO);

        let outbound = RetryPolicy::outbound_default();
        assert!(outbound.max_attempts >= 2);
        assert!(outbound.base_delay <= outbound.max_delay);

        let rclone = ResiliencePolicy::rclone_default();
        assert!(rclone.breaker.base_cooldown <= rclone.breaker.max_cooldown);

        let mp_fallback = ResiliencePolicy::moviepilot_fallback();
        assert_eq!(mp_fallback.retry.max_attempts, 1);
    }
}
