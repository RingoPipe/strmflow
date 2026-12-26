use super::GdriveDriveClient;
use crate::gdrive::RequestAbortCtx;

pub(super) const TRANSFER_MAX_RETRIES: u32 = 4;

pub(in crate::gdrive) struct TransferRetryCtx<'a> {
    pub method_label: &'static str,
    pub operation: &'static str,
    pub target_label: &'a str,
    pub http_err_prefix: &'static str,
    pub network_err_prefix: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

pub(in crate::gdrive) enum TransferSuccessOutcome<T> {
    Done(T),
    RetryNetwork(anyhow::Error),
}

pub(super) fn is_retryable_transfer_status(status: reqwest::StatusCode, err_text: &str) -> bool {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return true;
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        let low = err_text.to_ascii_lowercase();
        if (low.contains("ratelimitexceeded") || low.contains("userratelimitexceeded"))
            && !low.contains("downloadquotaexceeded")
            && !low.contains("dailylimitexceeded")
        {
            return true;
        }
    }
    false
}

pub(super) fn transfer_retry_reason(status: reqwest::StatusCode) -> &'static str {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        "429"
    } else if status == reqwest::StatusCode::FORBIDDEN {
        "403_rate_limit"
    } else {
        "5xx"
    }
}

impl GdriveDriveClient<'_> {
    pub(super) fn transfer_backoff_duration(&self, attempt: u32) -> std::time::Duration {
        let jitter = rand::Rng::gen_range(&mut rand::thread_rng(), 150..650);
        let default_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
        self.inner.compute_backoff_duration(default_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdrive::GoogleDriveHub;
    use reqwest::StatusCode;
    use std::time::Duration;

    #[test]
    fn test_is_retryable_transfer_status_matrix() {
        assert!(is_retryable_transfer_status(
            StatusCode::TOO_MANY_REQUESTS,
            ""
        ));
        assert!(is_retryable_transfer_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            ""
        ));
        assert!(is_retryable_transfer_status(
            StatusCode::BAD_GATEWAY,
            "upstream reset"
        ));
        assert!(is_retryable_transfer_status(
            StatusCode::SERVICE_UNAVAILABLE,
            ""
        ));
        assert!(is_retryable_transfer_status(
            StatusCode::GATEWAY_TIMEOUT,
            ""
        ));

        // 403 is retryable only for transient rate-limit reasons, not quota exhaustion or ACL denial.
        assert!(is_retryable_transfer_status(
            StatusCode::FORBIDDEN,
            r#"{"error":{"errors":[{"reason":"rateLimitExceeded"}]}}"#
        ));
        assert!(is_retryable_transfer_status(
            StatusCode::FORBIDDEN,
            "userRateLimitExceeded"
        ));
        assert!(!is_retryable_transfer_status(
            StatusCode::FORBIDDEN,
            "rateLimitExceeded downloadQuotaExceeded"
        ));
        assert!(!is_retryable_transfer_status(
            StatusCode::FORBIDDEN,
            "userRateLimitExceeded dailyLimitExceeded"
        ));
        assert!(!is_retryable_transfer_status(
            StatusCode::FORBIDDEN,
            "insufficientFilePermissions"
        ));
        assert!(!is_retryable_transfer_status(StatusCode::BAD_REQUEST, ""));
        assert!(!is_retryable_transfer_status(StatusCode::UNAUTHORIZED, ""));
        assert!(!is_retryable_transfer_status(StatusCode::NOT_FOUND, ""));
    }

    #[test]
    fn test_transfer_retry_reason_and_backoff_bounds() {
        assert_eq!(transfer_retry_reason(StatusCode::TOO_MANY_REQUESTS), "429");
        assert_eq!(
            transfer_retry_reason(StatusCode::FORBIDDEN),
            "403_rate_limit"
        );
        assert_eq!(
            transfer_retry_reason(StatusCode::SERVICE_UNAVAILABLE),
            "5xx"
        );

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        let d0 = hub.drive().transfer_backoff_duration(0);
        assert!(d0 >= Duration::from_millis(1_150) && d0 < Duration::from_millis(1_650));
        let d_cap = hub.drive().transfer_backoff_duration(10);
        assert!(d_cap >= Duration::from_millis(16_150) && d_cap < Duration::from_millis(16_650));

        hub.set_retry_backoff_ms(7);
        assert_eq!(
            hub.drive().transfer_backoff_duration(3),
            Duration::from_millis(7)
        );
    }
}
