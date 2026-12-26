use super::super::StreamDownloadRetryPolicy;
use crate::gdrive::drive::{
    is_retryable_transfer_status, transfer_retry_reason, GdriveDriveClient,
};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

pub(super) struct StreamRetryState {
    max_attempts: u32,
    sleep_on_retry: bool,
    attempt: u32,
    refreshed_auth: bool,
}

impl StreamRetryState {
    pub(super) fn new(policy: StreamDownloadRetryPolicy) -> Self {
        Self {
            max_attempts: policy.max_http_attempts.max(1),
            sleep_on_retry: policy.sleep_on_retry,
            attempt: 0,
            refreshed_auth: false,
        }
    }

    fn can_refresh_auth(&self) -> bool {
        !self.refreshed_auth && (self.attempt == 0 || self.attempt + 1 < self.max_attempts)
    }

    fn has_remaining_attempt(&self) -> bool {
        self.attempt + 1 < self.max_attempts
    }
}

impl GdriveDriveClient<'_> {
    pub(super) async fn handle_stream_error_response(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        resp: reqwest::Response,
        abort_ctx: Option<RequestAbortCtx<'_>>,
        state: &mut StreamRetryState,
    ) -> Result<()> {
        let status = resp.status();
        let retry_after = self.inner.parse_retry_after_headers(resp.headers());
        let txt = match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await
        {
            Ok(t) => t,
            Err(_) => bail!("任务已取消"),
        };
        if status == reqwest::StatusCode::UNAUTHORIZED && state.can_refresh_auth() {
            state.refreshed_auth = true;
            crate::metrics::record_gdrive_retry("GET", "401");
            match self
                .inner
                .auth()
                .get_access_token_controlled(acc, true, abort_ctx)
                .await?
            {
                ControlledTokenOutcome::Token(_) => return Ok(()),
                ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
            }
        }
        let is_retryable = is_retryable_transfer_status(status, &txt);
        if is_retryable
            && (status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::FORBIDDEN)
        {
            if let Some(ra) = retry_after {
                self.inner.apply_retry_after_cooldown(&acc.id, ra);
            }
        }
        if is_retryable && state.has_remaining_attempt() {
            crate::metrics::record_gdrive_retry("GET", transfer_retry_reason(status));
            if state.sleep_on_retry {
                let local_dur = self.transfer_backoff_duration(state.attempt);
                let dur = compute_rate_limit_delay(local_dur, retry_after);
                if self
                    .inner
                    .sleep_retry_backoff(dur, abort_ctx)
                    .await
                    .is_some()
                {
                    bail!("任务已取消");
                }
            }
            state.attempt += 1;
            return Ok(());
        }
        bail!("下载文件 {} 失败 ({})：{}", file_id, status, txt);
    }

    pub(super) async fn handle_stream_network_error(
        &self,
        file_id: &str,
        err: reqwest::Error,
        abort_ctx: Option<RequestAbortCtx<'_>>,
        state: &mut StreamRetryState,
    ) -> Result<()> {
        if state.has_remaining_attempt() {
            crate::metrics::record_gdrive_retry("GET", "network");
            if state.sleep_on_retry
                && self
                    .inner
                    .sleep_retry_backoff(self.transfer_backoff_duration(state.attempt), abort_ctx)
                    .await
                    .is_some()
            {
                bail!("任务已取消");
            }
            state.attempt += 1;
            return Ok(());
        }
        Err(anyhow::Error::new(err).context(format!("下载文件 {} 发生网络错误", file_id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stream_retry_state_clamps_zero_attempts_and_bounds_auth_refresh() {
        let mut zero_policy = StreamRetryState::new(StreamDownloadRetryPolicy {
            max_http_attempts: 0,
            sleep_on_retry: false,
            max_stream_attempts: 1,
        });
        assert_eq!(zero_policy.max_attempts, 1);
        assert!(zero_policy.can_refresh_auth());
        assert!(!zero_policy.has_remaining_attempt());
        zero_policy.refreshed_auth = true;
        assert!(!zero_policy.can_refresh_auth());

        let mut full = StreamRetryState::new(StreamDownloadRetryPolicy::full());
        assert!(full.has_remaining_attempt());
        assert!(full.can_refresh_auth());
        full.attempt = full.max_attempts - 1;
        assert!(!full.has_remaining_attempt());
        assert!(!full.can_refresh_auth());
    }
}
