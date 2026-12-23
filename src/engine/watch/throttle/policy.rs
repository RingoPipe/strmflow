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
