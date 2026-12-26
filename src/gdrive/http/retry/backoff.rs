use super::super::compute_rate_limit_delay;
use crate::gdrive::HubInner;
use rand::Rng;
use std::time::Duration;

const MAX_LINEAR_RETRY_BACKOFF_MS: u64 = 30_000;

impl HubInner {
    pub(super) fn linear_retry_backoff(
        &self,
        attempt: u32,
        max_delay: Option<Duration>,
    ) -> Duration {
        let base_ms = 1000u64
            .saturating_mul((attempt as u64).saturating_add(1))
            .min(MAX_LINEAR_RETRY_BACKOFF_MS);
        let mut dur = self.compute_backoff_duration(base_ms);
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
        let capped_retry_after = retry_after.map(|ra| ra.min(self.retry_after_cap()));
        compute_rate_limit_delay(local_dur, capped_retry_after)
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

#[cfg(test)]
mod tests {
    use crate::gdrive::GoogleDriveHub;
    use std::time::Duration;

    #[test]
    fn test_http_retry_backoff_linear_rate_limit_and_server_error_bounds() {
        let hub = GoogleDriveHub::new("", 50.0).unwrap();

        assert_eq!(
            hub.inner.linear_retry_backoff(0, None),
            Duration::from_secs(1)
        );
        assert_eq!(
            hub.inner.linear_retry_backoff(2, None),
            Duration::from_secs(3)
        );
        assert_eq!(
            hub.inner
                .linear_retry_backoff(5, Some(Duration::from_millis(1500))),
            Duration::from_millis(1500)
        );

        let rl_default = hub.inner.rate_limit_retry_backoff(0, None);
        assert!(
            rl_default >= Duration::from_millis(1_200) && rl_default < Duration::from_millis(1_850)
        );
        let rl_capped = hub.inner.rate_limit_retry_backoff(9, None);
        assert!(
            rl_capped >= Duration::from_millis(32_200) && rl_capped < Duration::from_millis(32_850)
        );
        let rl_with_header = hub
            .inner
            .rate_limit_retry_backoff(0, Some(Duration::from_secs(60)));
        assert_eq!(rl_with_header, Duration::from_secs(60));

        let srv_default = hub.inner.server_error_retry_backoff(0, None);
        assert!(
            srv_default >= Duration::from_millis(1_200)
                && srv_default < Duration::from_millis(1_700)
        );
        let srv_capped = hub
            .inner
            .server_error_retry_backoff(8, Some(Duration::from_secs(5)));
        assert_eq!(srv_capped, Duration::from_secs(5));

        // Explicit retry_backoff_override_ms overrides base delay while preserving Retry-After max and cap.
        hub.set_retry_backoff_ms(25);
        assert_eq!(
            hub.inner.linear_retry_backoff(3, None),
            Duration::from_millis(25)
        );
        assert_eq!(
            hub.inner
                .linear_retry_backoff(3, Some(Duration::from_millis(10))),
            Duration::from_millis(10)
        );
        assert_eq!(
            hub.inner
                .rate_limit_retry_backoff(2, Some(Duration::from_millis(80))),
            Duration::from_millis(80)
        );
        assert_eq!(
            hub.inner.server_error_retry_backoff(2, None),
            Duration::from_millis(25)
        );

        // Overflow-safe linear backoff caps at 30s and rate-limit backoff enforces retry_after_cap.
        let hub_caps = GoogleDriveHub::new("", 50.0).unwrap();
        assert_eq!(
            hub_caps.inner.linear_retry_backoff(u32::MAX, None),
            Duration::from_secs(30)
        );
        hub_caps.set_retry_after_cap(Duration::from_secs(12));
        assert_eq!(
            hub_caps
                .inner
                .rate_limit_retry_backoff(0, Some(Duration::from_secs(9_999))),
            Duration::from_secs(12)
        );
    }
}
