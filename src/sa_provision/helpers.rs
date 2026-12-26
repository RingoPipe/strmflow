#[cfg(not(test))]
use chrono::Utc;
use std::time::Duration;

use crate::job_control::JobControl;

pub(crate) use crate::drive_role::normalize_sa_drive_role as normalize_drive_perm_role;

pub(crate) async fn gentle_throttle_sleep_duration(
    dur: Duration,
    ctrl: Option<&JobControl>,
) -> bool {
    if let Some(ctrl) = ctrl {
        if ctrl.is_cancelled() {
            return true;
        }
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => true,
            _ = tokio::time::sleep(dur) => ctrl.is_cancelled(),
        }
    } else {
        tokio::time::sleep(dur).await;
        false
    }
}

#[cfg(test)]
pub(crate) async fn gentle_throttle_sleep(
    _base_ms: u64,
    _jitter_ms: u64,
    ctrl: Option<&JobControl>,
) -> bool {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        return true;
    }
    tokio::task::yield_now().await;
    ctrl.is_some_and(JobControl::is_cancelled)
}

#[cfg(not(test))]
pub(crate) async fn gentle_throttle_sleep(
    base_ms: u64,
    jitter_ms: u64,
    ctrl: Option<&JobControl>,
) -> bool {
    let jitter = if jitter_ms > 0 {
        (Utc::now().timestamp_subsec_nanos() as u64) % jitter_ms
    } else {
        0
    };
    gentle_throttle_sleep_duration(Duration::from_millis(base_ms + jitter), ctrl).await
}

/// Determines whether a `create_service_account_key` error is transient (such as Google IAM
/// eventual-consistency 404 propagation delay, 429 rate-limit, 5xx, or network timeout) and
/// therefore worth retrying with exponential backoff.
pub(crate) fn is_retryable_sa_key_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    // Never retry hard configuration, org-policy, scope, or permission failures
    if low.contains("尚未启用")
        || low.contains("缺少 gcp")
        || low.contains("只读保护")
        || low.contains("service_disabled")
        || low.contains("accessnotconfigured")
        || low.contains("permission_denied")
        || low.contains("key_creation_disabled")
        || low.contains("disableserviceaccountkeycreation")
        || low.contains("maximum number of keys")
        || low.contains("invalid_argument")
        || low.contains("failed_precondition")
        || low.contains("http 403")
        || low.contains("403 forbidden")
        || low.contains("\"code\": 403")
        || low.contains("\"code\":403")
        || low.contains("http 400")
        || low.contains("400 bad request")
        || low.contains("\"code\": 400")
        || low.contains("\"code\":400")
    {
        return false;
    }

    low.contains("http 404")
        || low.contains("404 not found")
        || low.contains("\"code\": 404")
        || low.contains("\"code\":404")
        || low.contains("not_found")
        || low.contains("not found")
        || low.contains("does not exist")
        || low.contains("unknown service account")
        || low.contains("http 409")
        || low.contains("aborted")
        || low.contains("concurrent")
        || low.contains("http 429")
        || low.contains("too many requests")
        || low.contains("rate_limit")
        || low.contains("ratelimitexceeded")
        || low.contains("resource_exhausted")
        || low.contains("http 500")
        || low.contains("http 502")
        || low.contains("http 503")
        || low.contains("http 504")
        || low.contains("unavailable")
        || low.contains("internal")
        || low.contains("deadline_exceeded")
        || low.contains("timeout")
        || low.contains("timed out")
        || low.contains("max retries exceeded")
        || low.contains("超过最大重试次数")
        || low.contains("connection")
        || low.contains("reset")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[tokio::test]
    async fn test_gentle_throttle_sleep_duration_exits_promptly_on_cancel() {
        let ctrl = Arc::new(JobControl::new());
        let ctrl_cancel = Arc::clone(&ctrl);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            ctrl_cancel.cancel();
        });

        let started = Instant::now();
        let cancelled =
            gentle_throttle_sleep_duration(Duration::from_secs(30), Some(ctrl.as_ref())).await;
        assert!(cancelled, "sleep must report cancellation");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancelled throttle sleep must exit promptly (elapsed {:?})",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn test_gentle_throttle_sleep_duration_and_test_helper_paths() {
        assert!(!gentle_throttle_sleep_duration(Duration::from_millis(1), None).await);

        let ctrl = JobControl::new();
        assert!(!gentle_throttle_sleep_duration(Duration::from_millis(1), Some(&ctrl)).await);
        assert!(!gentle_throttle_sleep(1000, 500, None).await);
        assert!(!gentle_throttle_sleep(1000, 500, Some(&ctrl)).await);

        ctrl.cancel();
        assert!(gentle_throttle_sleep_duration(Duration::from_secs(30), Some(&ctrl)).await);
        assert!(gentle_throttle_sleep(1000, 500, Some(&ctrl)).await);
    }

    #[test]
    fn test_is_retryable_sa_key_error_precedence_and_unknown_errors() {
        assert!(!is_retryable_sa_key_error(""));
        assert!(!is_retryable_sa_key_error("unexpected serialization error"));
        assert!(!is_retryable_sa_key_error(
            "HTTP 403 Forbidden: connection timed out while checking permission"
        ));
        assert!(!is_retryable_sa_key_error(
            "FAILED_PRECONDITION: 404 not found"
        ));
        assert!(!is_retryable_sa_key_error("缺少 GCP IAM 权限导致 HTTP 500"));
        assert!(is_retryable_sa_key_error("HTTP 504 DEADLINE_EXCEEDED"));
        assert!(is_retryable_sa_key_error(
            "请求超过最大重试次数，请稍后再试"
        ));
        assert!(is_retryable_sa_key_error("{\"code\": 404}"));
    }
}
