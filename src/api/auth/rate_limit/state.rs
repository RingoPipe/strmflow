use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

const LOGIN_PER_IP_WINDOW: Duration = Duration::from_secs(300);
pub(in crate::api::auth) const LOGIN_PER_IP_MAX_FAILURES: usize = 5;
const LOGIN_BASE_LOCKOUT_SECS: u64 = 15;
const LOGIN_MAX_LOCKOUT_SECS: u64 = 900;
const LOGIN_GLOBAL_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_GLOBAL_MAX_FAILURES: usize = 30;
const LOGIN_GLOBAL_LOCKOUT_SECS: u64 = 30;
const LOGIN_MAX_TRACKED_IPS: usize = 4096;
const LOGIN_PRUNE_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub(in crate::api::auth) struct LoginAttemptState {
    pub(super) failures: VecDeque<Instant>,
    pub(super) locked_until: Option<Instant>,
    pub(super) last_seen: Instant,
}

impl LoginAttemptState {
    pub(super) const fn new(now: Instant) -> Self {
        Self {
            failures: VecDeque::new(),
            locked_until: None,
            last_seen: now,
        }
    }

    pub(super) fn prune_failures(&mut self, now: Instant, window: Duration) {
        while let Some(&oldest) = self.failures.front() {
            if now.saturating_duration_since(oldest) >= window {
                self.failures.pop_front();
            } else {
                break;
            }
        }
        if self.locked_until.is_some_and(|until| until <= now) {
            self.locked_until = None;
        }
    }

    pub(super) fn is_locked(&self, now: Instant) -> bool {
        self.locked_until.is_some_and(|until| until > now)
    }

    pub(super) fn is_expired(&self, now: Instant, window: Duration) -> bool {
        if self.is_locked(now) {
            return false;
        }
        self.failures
            .back()
            .is_none_or(|&latest| now.saturating_duration_since(latest) >= window)
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::api::auth) struct LoginRateLimits {
    pub(in crate::api::auth) per_ip_window: Duration,
    pub(in crate::api::auth) per_ip_max_failures: usize,
    pub(in crate::api::auth) base_lockout_secs: u64,
    pub(in crate::api::auth) max_lockout_secs: u64,
    pub(in crate::api::auth) global_window: Duration,
    pub(in crate::api::auth) global_max_failures: usize,
    pub(in crate::api::auth) global_lockout_secs: u64,
    pub(in crate::api::auth) max_entries: usize,
    pub(in crate::api::auth) prune_interval: Duration,
}

impl Default for LoginRateLimits {
    fn default() -> Self {
        Self {
            per_ip_window: LOGIN_PER_IP_WINDOW,
            per_ip_max_failures: LOGIN_PER_IP_MAX_FAILURES,
            base_lockout_secs: LOGIN_BASE_LOCKOUT_SECS,
            max_lockout_secs: LOGIN_MAX_LOCKOUT_SECS,
            global_window: LOGIN_GLOBAL_WINDOW,
            global_max_failures: LOGIN_GLOBAL_MAX_FAILURES,
            global_lockout_secs: LOGIN_GLOBAL_LOCKOUT_SECS,
            max_entries: LOGIN_MAX_TRACKED_IPS,
            prune_interval: LOGIN_PRUNE_INTERVAL,
        }
    }
}

pub(super) fn remaining_retry_after_secs(until: Instant, now: Instant) -> Option<u64> {
    if until <= now {
        return None;
    }
    let rem = until.saturating_duration_since(now);
    let secs = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
    Some(secs.max(1))
}

pub(super) fn compute_lockout_secs(
    failure_count: usize,
    max_failures: usize,
    base_lockout_secs: u64,
    max_lockout_secs: u64,
) -> u64 {
    let excess = u32::try_from(failure_count.saturating_sub(max_failures).min(10)).unwrap_or(10);
    base_lockout_secs
        .saturating_mul(1u64 << excess)
        .min(max_lockout_secs)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn remaining_retry_after_secs_rounds_up_subsecond_remainders() {
        let now = Instant::now();
        assert_eq!(remaining_retry_after_secs(now, now), None);
        assert_eq!(
            remaining_retry_after_secs(now + Duration::from_millis(1), now),
            Some(1)
        );
        assert_eq!(
            remaining_retry_after_secs(now + Duration::from_secs(5), now),
            Some(5)
        );
        assert_eq!(
            remaining_retry_after_secs(now + Duration::from_millis(5_001), now),
            Some(6)
        );
    }

    #[test]
    fn compute_lockout_secs_applies_exponential_backoff_and_caps() {
        assert_eq!(compute_lockout_secs(5, 5, 15, 900), 15);
        assert_eq!(compute_lockout_secs(6, 5, 15, 900), 30);
        assert_eq!(compute_lockout_secs(7, 5, 15, 900), 60);
        assert_eq!(compute_lockout_secs(20, 5, 15, 900), 900);
        assert_eq!(compute_lockout_secs(2, 5, 15, 900), 15);
        assert_eq!(compute_lockout_secs(20, 5, u64::MAX, u64::MAX), u64::MAX);
    }

    #[test]
    fn login_attempt_state_expiry_respects_active_lockout() {
        let t0 = Instant::now();
        let window = Duration::from_secs(60);
        let mut state = LoginAttemptState::new(t0);
        assert!(state.is_expired(t0, window));

        state.failures.push_back(t0);
        assert!(!state.is_expired(t0 + Duration::from_secs(59), window));
        assert!(state.is_expired(t0 + Duration::from_secs(60), window));

        // Active lock prevents expiry even when failure queue is empty.
        state.failures.clear();
        state.locked_until = Some(t0 + Duration::from_secs(120));
        assert!(!state.is_expired(t0 + Duration::from_secs(100), window));
        assert!(state.is_expired(t0 + Duration::from_secs(120), window));
    }
}
