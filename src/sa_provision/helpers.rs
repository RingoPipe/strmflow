#[cfg(not(test))]
use chrono::Utc;
#[cfg(not(test))]
use std::time::Duration;

pub(crate) use crate::drive_role::normalize_sa_drive_role as normalize_drive_perm_role;

#[cfg(test)]
pub(crate) async fn gentle_throttle_sleep(_base_ms: u64, _jitter_ms: u64) {
    tokio::task::yield_now().await;
}

#[cfg(not(test))]
pub(crate) async fn gentle_throttle_sleep(base_ms: u64, jitter_ms: u64) {
    let jitter = if jitter_ms > 0 {
        (Utc::now().timestamp_subsec_nanos() as u64) % jitter_ms
    } else {
        0
    };
    tokio::time::sleep(Duration::from_millis(base_ms + jitter)).await;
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
