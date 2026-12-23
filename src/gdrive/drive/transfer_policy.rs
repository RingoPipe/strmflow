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
