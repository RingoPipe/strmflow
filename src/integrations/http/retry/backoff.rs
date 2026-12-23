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
    let jittered_ms = (raw.as_millis() as u64).saturating_mul(jitter_pct) / 100;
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
