use super::policy::RetryPolicy;
use chrono::{DateTime, Utc};
use rand::Rng;
use reqwest::header::HeaderMap;
use std::time::Duration;

pub(in crate::integrations) fn parse_retry_after(
    headers: &HeaderMap,
    now: DateTime<Utc>,
) -> Option<Duration> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let delta = dt.with_timezone(&Utc).signed_duration_since(now);
        return Some(delta.to_std().unwrap_or(Duration::ZERO));
    }
    None
}

pub(in crate::integrations) fn compute_backoff_delay(
    policy: RetryPolicy,
    attempt: usize,
) -> Duration {
    if policy.base_delay.is_zero() {
        return Duration::ZERO;
    }
    let shift = attempt.saturating_sub(1).min(6) as u32;
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    let raw = policy
        .base_delay
        .saturating_mul(factor)
        .min(policy.max_delay);
    let jitter_pct: u64 = rand::thread_rng().gen_range(80..=120);
    let raw_ms = u64::try_from(raw.as_millis()).unwrap_or(u64::MAX);
    let jittered_ms = raw_ms.saturating_mul(jitter_pct) / 100;
    Duration::from_millis(jittered_ms).min(policy.max_delay)
}

pub(in crate::integrations) fn resolve_retry_delay(
    policy: RetryPolicy,
    attempt: usize,
    headers: Option<&HeaderMap>,
    now: DateTime<Utc>,
) -> Option<Duration> {
    if let Some(retry_after) = headers.and_then(|h| parse_retry_after(h, now)) {
        if retry_after > policy.max_retry_after {
            return None;
        }
        return Some(retry_after);
    }
    Some(compute_backoff_delay(policy, attempt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use reqwest::header::{HeaderValue, RETRY_AFTER};

    #[test]
    fn parse_retry_after_handles_empty_invalid_zero_and_past_http_date() {
        let now = Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap();

        let empty_headers = HeaderMap::new();
        assert_eq!(parse_retry_after(&empty_headers, now), None);

        let mut blank = HeaderMap::new();
        blank.insert(RETRY_AFTER, HeaderValue::from_static("   "));
        assert_eq!(parse_retry_after(&blank, now), None);

        let mut invalid = HeaderMap::new();
        invalid.insert(RETRY_AFTER, HeaderValue::from_static("not-a-date"));
        assert_eq!(parse_retry_after(&invalid, now), None);

        let mut zero_secs = HeaderMap::new();
        zero_secs.insert(RETRY_AFTER, HeaderValue::from_static(" 0 "));
        assert_eq!(parse_retry_after(&zero_secs, now), Some(Duration::ZERO));

        let mut past_date = HeaderMap::new();
        past_date.insert(
            RETRY_AFTER,
            HeaderValue::from_static("Fri, 01 May 2026 11:59:30 GMT"),
        );
        assert_eq!(parse_retry_after(&past_date, now), Some(Duration::ZERO));

        let mut future_date = HeaderMap::new();
        future_date.insert(
            RETRY_AFTER,
            HeaderValue::from_static("Fri, 01 May 2026 12:00:07 GMT"),
        );
        assert_eq!(
            parse_retry_after(&future_date, now),
            Some(Duration::from_secs(7))
        );
    }

    #[test]
    fn compute_backoff_delay_handles_zero_base_and_caps_at_max_delay() {
        let zero_policy = RetryPolicy::no_retry();
        assert_eq!(compute_backoff_delay(zero_policy, 1), Duration::ZERO);
        assert_eq!(compute_backoff_delay(zero_policy, 100), Duration::ZERO);

        let policy = RetryPolicy {
            max_attempts: 5,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(500),
            max_retry_after: Duration::from_secs(5),
        };
        for attempt in [0, 1, 2, 10, usize::MAX] {
            let delay = compute_backoff_delay(policy, attempt);
            assert!(delay <= policy.max_delay);
        }
    }

    #[test]
    fn resolve_retry_delay_falls_back_to_backoff_and_enforces_cap() {
        let now = Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap();
        let policy = RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(1),
            max_retry_after: Duration::from_secs(3),
        };

        let no_hdr = resolve_retry_delay(policy, 1, None, now);
        assert!(no_hdr.is_some_and(|d| d <= policy.max_delay));

        let mut within = HeaderMap::new();
        within.insert(RETRY_AFTER, HeaderValue::from_static("3"));
        assert_eq!(
            resolve_retry_delay(policy, 1, Some(&within), now),
            Some(Duration::from_secs(3))
        );

        let mut exceeded = HeaderMap::new();
        exceeded.insert(RETRY_AFTER, HeaderValue::from_static("4"));
        assert_eq!(resolve_retry_delay(policy, 1, Some(&exceeded), now), None);
    }
}
