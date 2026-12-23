use super::super::compute_rate_limit_delay;
use crate::gdrive::HubInner;
use rand::Rng;
use std::time::Duration;

impl HubInner {
    pub(super) fn linear_retry_backoff(
        &self,
        attempt: u32,
        max_delay: Option<Duration>,
    ) -> Duration {
        let mut dur = self.compute_backoff_duration(1000 * (attempt as u64 + 1));
        if let Some(cap) = max_delay {
            dur = dur.min(cap);
        }
        dur
    }

    pub(super) fn rate_limit_retry_backoff(
        &self,
        attempt: u32,
        retry_after: Option<Duration>,
    ) -> Duration {
        let jitter = rand::thread_rng().gen_range(200..850);
        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
        let local_dur = self.compute_backoff_duration(backoff_ms);
        compute_rate_limit_delay(local_dur, retry_after)
    }

    pub(super) fn server_error_retry_backoff(
        &self,
        attempt: u32,
        max_delay: Option<Duration>,
    ) -> Duration {
        let jitter = rand::thread_rng().gen_range(200..700);
        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
        let mut dur = self.compute_backoff_duration(backoff_ms);
        if let Some(cap) = max_delay {
            dur = dur.min(cap);
        }
        dur
    }
}
