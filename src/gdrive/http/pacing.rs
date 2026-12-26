use crate::gdrive::{AbortReason, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use chrono::{DateTime, Utc};
use reqwest::header::HeaderMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in crate::gdrive) const DEFAULT_MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

pub(in crate::gdrive) fn parse_retry_after_at(
    raw: &str,
    now: DateTime<Utc>,
    max_cap: Duration,
) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(max_cap));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let delta = dt.with_timezone(&Utc).signed_duration_since(now);
        let dur = delta.to_std().unwrap_or(Duration::ZERO);
        return Some(dur.min(max_cap));
    }
    None
}

pub(in crate::gdrive) fn compute_rate_limit_delay(
    local_backoff: Duration,
    retry_after: Option<Duration>,
) -> Duration {
    retry_after.map_or(local_backoff, |ra| local_backoff.max(ra))
}

impl HubInner {
    pub(in crate::gdrive) fn effective_rate_interval(&self, acc: &GoogleAccount) -> Duration {
        let raw_default = f64::from_bits(self.qps_limit.load(Ordering::Acquire));
        let default_qps = if raw_default.is_finite() {
            raw_default
        } else {
            5.0
        };
        let qps = acc
            .qps_limit
            .filter(|v| v.is_finite())
            .unwrap_or(default_qps)
            .clamp(0.2, 500.0);
        Duration::from_secs_f64(1.0 / qps)
    }

    pub(in crate::gdrive) async fn acquire_rate_slot_for(&self, acc: &GoogleAccount) {
        let _ = self.acquire_rate_slot_for_controlled(acc, None).await;
    }

    pub(in crate::gdrive) async fn acquire_rate_slot_for_controlled(
        &self,
        acc: &GoogleAccount,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> std::result::Result<(), AbortReason> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Err(reason);
            }
        }
        let wait_started = Instant::now();
        let pacer = {
            let mut slots = self.account_slots.lock();
            slots
                .entry(acc.id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(self.now())))
                .clone()
        };

        let mut next_slot = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => {
                    crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                    return Err(reason);
                }
                guard = pacer.lock() => guard,
            }
        } else {
            pacer.lock().await
        };

        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                return Err(reason);
            }
        }

        let min_interval = self.effective_rate_interval(acc);
        let now = self.now();
        let wait = next_slot.saturating_duration_since(now).min(min_interval);
        let (finished_at, next_interval) = if !wait.is_zero() {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.sleep_interruptible(wait).await {
                    crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
                    return Err(reason);
                }
            } else {
                tokio::time::sleep(wait).await;
            }
            // Re-read live qps_limit after sleep so a concurrent reconfigure applies immediately.
            (self.now(), self.effective_rate_interval(acc))
        } else {
            (now, min_interval)
        };

        *next_slot = finished_at
            .checked_add(next_interval)
            .unwrap_or(finished_at);
        drop(next_slot);
        crate::metrics::record_gdrive_rate_slot_wait(wait_started.elapsed());
        Ok(())
    }

    pub(in crate::gdrive) fn compute_backoff_duration(&self, default_ms: u64) -> Duration {
        if let Some(override_ms) = *self.retry_backoff_override_ms.read() {
            return Duration::from_millis(override_ms);
        }
        Duration::from_millis(default_ms)
    }

    pub(in crate::gdrive) fn parse_retry_after_headers(
        &self,
        headers: &HeaderMap,
    ) -> Option<Duration> {
        let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
        parse_retry_after_at(raw, Utc::now(), self.retry_after_cap())
    }

    pub(in crate::gdrive) async fn sleep_retry_backoff(
        &self,
        dur: Duration,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Option<AbortReason> {
        if dur.is_zero() {
            return abort_ctx.and_then(|ctx| ctx.check_aborted());
        }
        if let Some(ctx) = abort_ctx {
            ctx.sleep_interruptible(dur).await
        } else {
            tokio::time::sleep(dur).await;
            None
        }
    }
}
