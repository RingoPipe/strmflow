use crate::job_control::JobControl;
use parking_lot::Mutex;
use rand::Rng;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MIN_QPS: f64 = 0.1;
const MAX_QPS: f64 = 20.0;
pub(super) const MAX_BACKOFF_SECS: u64 = 30;

#[derive(Debug)]
struct TokenBucketState {
    qps_limit: f64,
    jitter_min_ms: u64,
    jitter_max_ms: u64,
    next_allowed_at: Instant,
    backoff_until: Option<Instant>,
}

/// Per-drive token-bucket QPS limiter with randomized inter-request jitter,
/// exponential 429 backoff, and cooperative `JobControl` cancellation.
pub struct DriveRateLimiter {
    state: Mutex<TokenBucketState>,
}

impl DriveRateLimiter {
    pub fn new(qps_limit: f64, jitter_min_ms: u64, jitter_max_ms: u64) -> Self {
        let (qps, jmin, jmax) = sanitize_limits(qps_limit, jitter_min_ms, jitter_max_ms);
        Self {
            state: Mutex::new(TokenBucketState {
                qps_limit: qps,
                jitter_min_ms: jmin,
                jitter_max_ms: jmax,
                next_allowed_at: Instant::now(),
                backoff_until: None,
            }),
        }
    }

    pub fn update_limits(&self, qps_limit: f64, jitter_min_ms: u64, jitter_max_ms: u64) {
        let (qps, jmin, jmax) = sanitize_limits(qps_limit, jitter_min_ms, jitter_max_ms);
        let mut st = self.state.lock();
        st.qps_limit = qps;
        st.jitter_min_ms = jmin;
        st.jitter_max_ms = jmax;
    }

    /// Waits for the next token slot plus jitter while honoring `JobControl` pause and cancel.
    /// Returns `Ok(true)` if permitted to proceed, `Ok(false)` if cancelled.
    pub async fn acquire(&self, control: Option<&JobControl>) -> bool {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return false;
            }
        }

        let wait_duration = {
            let mut st = self.state.lock();
            let now = Instant::now();
            let interval = Duration::from_secs_f64(1.0 / st.qps_limit);
            let jitter_ms = sample_jitter_ms(st.jitter_min_ms, st.jitter_max_ms);
            let jitter = Duration::from_millis(jitter_ms);

            let mut target = st.next_allowed_at.max(now);
            if let Some(backoff) = st.backoff_until {
                if backoff > target {
                    target = backoff;
                }
            }
            let wait = target.saturating_duration_since(now).saturating_add(jitter);
            let step = interval.saturating_add(jitter);
            st.next_allowed_at = target.checked_add(step).unwrap_or(target);
            wait
        };

        if !sleep_cancellable(wait_duration, control).await {
            return false;
        }
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return false;
            }
        }
        true
    }

    /// Computes and applies an exponential backoff window (or honors server `retry_after`,
    /// clamped to `MAX_BACKOFF_SECS`) after an HTTP 429 or upstream rate-limit error.
    /// Returns `false` if cancelled while waiting.
    pub async fn backoff_on_rate_limit(
        &self,
        attempt: usize,
        retry_after: Option<Duration>,
        control: Option<&JobControl>,
    ) -> bool {
        let max_backoff = Duration::from_secs(MAX_BACKOFF_SECS);
        let base_delay = retry_after.map(|d| d.min(max_backoff)).unwrap_or_else(|| {
            let exp_secs = (1u64 << attempt.min(5)).min(MAX_BACKOFF_SECS);
            Duration::from_secs(exp_secs)
        });
        let extra_jitter = {
            let st = self.state.lock();
            Duration::from_millis(sample_jitter_ms(st.jitter_min_ms, st.jitter_max_ms))
        };
        let total = base_delay.saturating_add(extra_jitter);
        {
            let mut st = self.state.lock();
            if let Some(until) = Instant::now().checked_add(total) {
                st.backoff_until = Some(st.backoff_until.map_or(until, |prev| prev.max(until)));
                if until > st.next_allowed_at {
                    st.next_allowed_at = until;
                }
            }
        }
        sleep_cancellable(total, control).await
    }
}

pub async fn sleep_cancellable(duration: Duration, control: Option<&JobControl>) -> bool {
    if duration.is_zero() {
        return !control.is_some_and(|c| c.is_cancelled());
    }
    if let Some(ctrl) = control {
        if ctrl.is_cancelled() {
            return false;
        }
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => false,
            _ = tokio::time::sleep(duration) => !ctrl.is_cancelled(),
        }
    } else {
        tokio::time::sleep(duration).await;
        true
    }
}

fn sanitize_limits(qps_limit: f64, jitter_min_ms: u64, jitter_max_ms: u64) -> (f64, u64, u64) {
    let qps = if qps_limit.is_finite() && qps_limit > 0.0 {
        qps_limit.clamp(MIN_QPS, MAX_QPS)
    } else {
        1.0
    };
    let jmin = jitter_min_ms.min(30_000);
    let jmax = jitter_max_ms.max(jmin).min(60_000);
    (qps, jmin, jmax)
}

fn sample_jitter_ms(min_ms: u64, max_ms: u64) -> u64 {
    if max_ms <= min_ms {
        return min_ms;
    }
    let mut rng = rand::thread_rng();
    rng.gen_range(min_ms..=max_ms)
}

#[derive(Default)]
pub struct RateLimiterRegistry {
    limiters: Mutex<HashMap<String, Arc<DriveRateLimiter>>>,
}

impl RateLimiterRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_drive(
        &self,
        drive_id: &str,
        qps_limit: f64,
        jitter_min_ms: u64,
        jitter_max_ms: u64,
    ) -> Arc<DriveRateLimiter> {
        let mut map = self.limiters.lock();
        if let Some(existing) = map.get(drive_id) {
            existing.update_limits(qps_limit, jitter_min_ms, jitter_max_ms);
            return Arc::clone(existing);
        }
        let limiter = Arc::new(DriveRateLimiter::new(
            qps_limit,
            jitter_min_ms,
            jitter_max_ms,
        ));
        map.insert(drive_id.to_string(), Arc::clone(&limiter));
        limiter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rate_limiter_respects_qps_and_jitter_bounds() {
        let limiter = DriveRateLimiter::new(20.0, 10, 20);
        let t0 = Instant::now();
        assert!(limiter.acquire(None).await);
        assert!(limiter.acquire(None).await);
        let elapsed = t0.elapsed();
        assert!(
            elapsed >= Duration::from_millis(50),
            "two calls at 20 QPS with >=10ms jitter should take >=50ms, got {:?}",
            elapsed
        );
    }

    #[tokio::test]
    async fn test_rate_limiter_cancels_promptly_via_job_control() {
        let limiter = Arc::new(DriveRateLimiter::new(0.1, 500, 1000));
        let ctrl = Arc::new(JobControl::new());
        let limiter_bg = Arc::clone(&limiter);
        let ctrl_bg = Arc::clone(&ctrl);

        let handle = tokio::spawn(async move { limiter_bg.acquire(Some(&ctrl_bg)).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        ctrl.cancel();

        let acquired = tokio::time::timeout(Duration::from_millis(600), handle)
            .await
            .expect("cancel must unblock acquire promptly")
            .expect("task join");
        assert!(!acquired);
    }

    #[tokio::test]
    async fn test_backoff_on_rate_limit_clamps_huge_retry_after_without_overflow() {
        let limiter = Arc::new(DriveRateLimiter::new(5.0, 0, 0));
        let ctrl = Arc::new(JobControl::new());
        let limiter_bg = Arc::clone(&limiter);
        let ctrl_bg = Arc::clone(&ctrl);

        let before = Instant::now();
        let handle = tokio::spawn(async move {
            limiter_bg
                .backoff_on_rate_limit(0, Some(Duration::from_secs(u64::MAX)), Some(&ctrl_bg))
                .await
        });
        tokio::time::sleep(Duration::from_millis(15)).await;
        ctrl.cancel();

        let completed = tokio::time::timeout(Duration::from_millis(600), handle)
            .await
            .expect("cancel must unblock backoff promptly")
            .expect("task join");
        assert!(!completed);

        let backoff_until = limiter
            .state
            .lock()
            .backoff_until
            .expect("backoff_until must be set");
        let bounded = backoff_until.saturating_duration_since(before);
        assert!(
            bounded <= Duration::from_secs(MAX_BACKOFF_SECS + 1),
            "backoff_until must be clamped to MAX_BACKOFF_SECS, got {:?}",
            bounded
        );
    }
}
