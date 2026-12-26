use super::types::WatchErrorClass;
use rand::Rng;
use std::time::Duration;

const WATCH_RENEWAL_BACKOFF_BASE_SECS: u64 = 30;
const WATCH_RENEWAL_BACKOFF_MAX_SECS: u64 = 3600;
pub(in crate::engine::watch) const WATCH_RENEWAL_SUPPRESSION_TTL_SECS: u64 = 6 * 3600;

pub(super) fn compute_transient_backoff_delay(
    failures: u32,
    retry_after: Option<Duration>,
) -> Duration {
    let max_delay = Duration::from_secs(WATCH_RENEWAL_BACKOFF_MAX_SECS);
    if let Some(ra) = retry_after.filter(|d| !d.is_zero()) {
        return ra.min(max_delay);
    }
    let exp = 1u64 << failures.saturating_sub(1).min(7);
    let base_secs = WATCH_RENEWAL_BACKOFF_BASE_SECS
        .saturating_mul(exp)
        .min(WATCH_RENEWAL_BACKOFF_MAX_SECS);
    let base_ms = base_secs.saturating_mul(1000);
    let max_jitter_ms = (base_ms / 4).max(1);
    let jitter_ms = rand::thread_rng().gen_range(0..=max_jitter_ms);
    Duration::from_millis(base_ms.saturating_add(jitter_ms)).min(max_delay)
}

pub(in crate::engine::watch) fn classify_register_watch_error(
    err: &anyhow::Error,
) -> WatchErrorClass {
    match crate::gdrive::watch_register_http_error(err) {
        Some((401, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((403, true, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((429 | 503, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((400 | 403 | 404, false, _)) => WatchErrorClass::Terminal,
        _ => WatchErrorClass::Transient { retry_after: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn test_compute_transient_backoff_delay_respects_retry_after_and_caps() {
        let max_delay = Duration::from_secs(WATCH_RENEWAL_BACKOFF_MAX_SECS);
        assert_eq!(
            compute_transient_backoff_delay(1, Some(Duration::from_secs(90))),
            Duration::from_secs(90)
        );
        assert_eq!(
            compute_transient_backoff_delay(1, Some(Duration::from_secs(99_999))),
            max_delay
        );

        // Zero Retry-After falls back to exponential backoff (base 30s + up to 25% jitter).
        let zero_ra = compute_transient_backoff_delay(1, Some(Duration::ZERO));
        assert!(zero_ra >= Duration::from_secs(WATCH_RENEWAL_BACKOFF_BASE_SECS));
        assert!(
            zero_ra
                <= Duration::from_secs(WATCH_RENEWAL_BACKOFF_BASE_SECS) + Duration::from_secs(8)
        );

        // High failure counts stay bounded at max_delay without overflow.
        let high = compute_transient_backoff_delay(u32::MAX, None);
        assert_eq!(high, max_delay);

        // Second failure starts at 60s base with <= 15s jitter.
        let second = compute_transient_backoff_delay(2, None);
        assert!(second >= Duration::from_secs(60));
        assert!(second <= Duration::from_secs(75));
    }

    #[test]
    fn test_classify_register_watch_error_defaults_non_http_to_transient() {
        let err = anyhow!("network timeout");
        assert_eq!(
            classify_register_watch_error(&err),
            WatchErrorClass::Transient { retry_after: None }
        );
    }
}
