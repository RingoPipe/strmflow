use super::state::{
    compute_lockout_secs, remaining_retry_after_secs, LoginAttemptState, LoginRateLimits,
};
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Debug)]
pub struct LoginRateLimiter {
    pub(in crate::api::auth) per_ip: HashMap<IpAddr, LoginAttemptState>,
    pub(in crate::api::auth) global_failures: VecDeque<Instant>,
    global_locked_until: Option<Instant>,
    last_pruned: Instant,
    per_ip_window: Duration,
    per_ip_max_failures: usize,
    base_lockout_secs: u64,
    max_lockout_secs: u64,
    global_window: Duration,
    global_max_failures: usize,
    global_lockout_secs: u64,
    max_entries: usize,
    prune_interval: Duration,
}

impl LoginRateLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(LoginRateLimits::default())
    }

    pub(in crate::api::auth) fn with_limits(limits: LoginRateLimits) -> Self {
        Self {
            per_ip: HashMap::new(),
            global_failures: VecDeque::new(),
            global_locked_until: None,
            last_pruned: Instant::now(),
            per_ip_window: limits.per_ip_window,
            per_ip_max_failures: limits.per_ip_max_failures.max(1),
            base_lockout_secs: limits.base_lockout_secs,
            max_lockout_secs: limits.max_lockout_secs,
            global_window: limits.global_window,
            global_max_failures: limits.global_max_failures.max(1),
            global_lockout_secs: limits.global_lockout_secs,
            max_entries: limits.max_entries.max(1),
            prune_interval: limits.prune_interval,
        }
    }

    fn prune_global(&mut self, now: Instant) {
        while let Some(&oldest) = self.global_failures.front() {
            if now.saturating_duration_since(oldest) >= self.global_window {
                self.global_failures.pop_front();
            } else {
                break;
            }
        }
        if self.global_locked_until.is_some_and(|until| until <= now) {
            self.global_locked_until = None;
        }
    }

    fn prune_expired(&mut self, now: Instant) {
        let window = self.per_ip_window;
        self.per_ip.retain(|_, state| {
            state.prune_failures(now, window);
            !state.is_expired(now, window)
        });
        self.prune_global(now);
        self.last_pruned = now;
    }

    fn maybe_prune(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last_pruned) >= self.prune_interval {
            self.prune_expired(now);
        }
    }

    fn evict_to_capacity(&mut self, now: Instant, target_cap: usize) {
        if self.per_ip.len() <= target_cap {
            return;
        }
        self.prune_expired(now);
        while self.per_ip.len() > target_cap {
            // Prefer evicting the oldest unlocked entry so distributed noise cannot flush locked IPs.
            let victim = self
                .per_ip
                .iter()
                .min_by(|(ip_a, state_a), (ip_b, state_b)| {
                    state_a
                        .is_locked(now)
                        .cmp(&state_b.is_locked(now))
                        .then_with(|| state_a.last_seen.cmp(&state_b.last_seen))
                        .then_with(|| ip_a.cmp(ip_b))
                })
                .map(|(ip, _)| *ip);
            let Some(ip) = victim else {
                break;
            };
            self.per_ip.remove(&ip);
        }
    }

    pub fn check_throttled(&mut self, ip: IpAddr, now: Instant) -> Option<u64> {
        self.maybe_prune(now);
        self.prune_global(now);

        let global_wait = self
            .global_locked_until
            .and_then(|until| remaining_retry_after_secs(until, now));

        let mut remove_expired_ip = false;
        let ip_wait = self.per_ip.get_mut(&ip).and_then(|state| {
            state.prune_failures(now, self.per_ip_window);
            if state.is_expired(now, self.per_ip_window) {
                remove_expired_ip = true;
                return None;
            }
            state
                .locked_until
                .and_then(|until| remaining_retry_after_secs(until, now))
        });
        if remove_expired_ip {
            self.per_ip.remove(&ip);
        }

        match (global_wait, ip_wait) {
            (Some(g), Some(i)) => Some(g.max(i)),
            (Some(g), None) => Some(g),
            (None, Some(i)) => Some(i),
            (None, None) => None,
        }
    }

    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        self.maybe_prune(now);
        if !self.per_ip.contains_key(&ip) && self.per_ip.len() >= self.max_entries {
            self.evict_to_capacity(now, self.max_entries.saturating_sub(1));
        }

        let per_ip_window = self.per_ip_window;
        let per_ip_max_failures = self.per_ip_max_failures;
        let base_lockout_secs = self.base_lockout_secs;
        let max_lockout_secs = self.max_lockout_secs;

        let entry = self
            .per_ip
            .entry(ip)
            .or_insert_with(|| LoginAttemptState::new(now));
        entry.prune_failures(now, per_ip_window);
        entry.failures.push_back(now);
        entry.last_seen = entry.last_seen.max(now);

        if entry.failures.len() >= per_ip_max_failures {
            let lockout_secs = compute_lockout_secs(
                entry.failures.len(),
                per_ip_max_failures,
                base_lockout_secs,
                max_lockout_secs,
            );
            let new_until = now + Duration::from_secs(lockout_secs);
            entry.locked_until = Some(
                entry
                    .locked_until
                    .map_or(new_until, |existing| existing.max(new_until)),
            );
        }

        self.prune_global(now);
        self.global_failures.push_back(now);
        if self.global_failures.len() >= self.global_max_failures {
            let new_global_until = now + Duration::from_secs(self.global_lockout_secs);
            self.global_locked_until = Some(
                self.global_locked_until
                    .map_or(new_global_until, |existing| existing.max(new_global_until)),
            );
        }
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.per_ip.remove(&ip);
    }
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn evict_to_capacity_preserves_locked_ips_over_unlocked_noise() {
        let t0 = Instant::now();
        let limits = LoginRateLimits {
            per_ip_window: Duration::from_secs(300),
            per_ip_max_failures: 2,
            base_lockout_secs: 60,
            max_lockout_secs: 300,
            global_window: Duration::from_secs(60),
            global_max_failures: 100,
            global_lockout_secs: 30,
            max_entries: 2,
            prune_interval: Duration::from_secs(600),
        };
        let mut limiter = LoginRateLimiter::with_limits(limits);

        let locked_ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let unlocked_ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let newcomer_ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

        limiter.record_failure(locked_ip, t0);
        limiter.record_failure(locked_ip, t0 + Duration::from_secs(1));
        assert!(limiter
            .check_throttled(locked_ip, t0 + Duration::from_secs(2))
            .is_some());

        // Unlocked IP arrives later, then a third IP triggers eviction.
        limiter.record_failure(unlocked_ip, t0 + Duration::from_secs(3));
        limiter.record_failure(newcomer_ip, t0 + Duration::from_secs(4));

        assert!(limiter.per_ip.contains_key(&locked_ip));
        assert!(!limiter.per_ip.contains_key(&unlocked_ip));
        assert!(limiter.per_ip.contains_key(&newcomer_ip));
    }

    #[test]
    fn check_throttled_returns_max_of_global_and_per_ip_lockout() {
        let t0 = Instant::now();
        let limits = LoginRateLimits {
            per_ip_window: Duration::from_secs(300),
            per_ip_max_failures: 2,
            base_lockout_secs: 45,
            max_lockout_secs: 300,
            global_window: Duration::from_secs(60),
            global_max_failures: 2,
            global_lockout_secs: 20,
            max_entries: 16,
            prune_interval: Duration::from_secs(600),
        };
        let mut limiter = LoginRateLimiter::with_limits(limits);
        let ip_a = IpAddr::V4(Ipv4Addr::new(10, 1, 0, 1));
        let ip_b = IpAddr::V4(Ipv4Addr::new(10, 1, 0, 2));

        limiter.record_failure(ip_a, t0);
        limiter.record_failure(ip_a, t0);

        // Both per-IP (45s) and global (20s) locks are active; ip_a sees max(45, 20) = 45.
        assert_eq!(limiter.check_throttled(ip_a, t0), Some(45));
        // Unrelated ip_b sees global lockout (20s), then clears once global expires.
        assert_eq!(limiter.check_throttled(ip_b, t0), Some(20));
        assert_eq!(
            limiter.check_throttled(ip_b, t0 + Duration::from_secs(20)),
            None
        );
        // ip_a remains locked for the remaining 25s.
        assert_eq!(
            limiter.check_throttled(ip_a, t0 + Duration::from_secs(20)),
            Some(25)
        );
    }

    #[test]
    fn check_throttled_removes_expired_ip_immediately_before_prune_interval() {
        let t0 = Instant::now();
        let limits = LoginRateLimits {
            per_ip_window: Duration::from_secs(10),
            per_ip_max_failures: 5,
            base_lockout_secs: 15,
            max_lockout_secs: 60,
            global_window: Duration::from_secs(60),
            global_max_failures: 100,
            global_lockout_secs: 30,
            max_entries: 16,
            prune_interval: Duration::from_secs(600),
        };
        let mut limiter = LoginRateLimiter::with_limits(limits);
        let ip = IpAddr::V4(Ipv4Addr::new(10, 2, 0, 1));

        limiter.record_failure(ip, t0);
        assert!(limiter.per_ip.contains_key(&ip));

        // Window elapsed (10s) well before prune_interval (600s); check_throttled evicts it.
        assert_eq!(
            limiter.check_throttled(ip, t0 + Duration::from_secs(10)),
            None
        );
        assert!(!limiter.per_ip.contains_key(&ip));
    }

    #[test]
    fn with_limits_clamps_zero_thresholds_and_evicts_oldest_locked_ip_deterministically() {
        let t0 = Instant::now();
        let limits = LoginRateLimits {
            per_ip_window: Duration::from_secs(300),
            per_ip_max_failures: 0,
            base_lockout_secs: 60,
            max_lockout_secs: 300,
            global_window: Duration::from_secs(60),
            global_max_failures: 0,
            global_lockout_secs: 10,
            max_entries: 0,
            prune_interval: Duration::from_secs(600),
        };
        let mut limiter = LoginRateLimiter::with_limits(limits);
        let ip_a = IpAddr::V4(Ipv4Addr::new(10, 3, 0, 1));
        let ip_b = IpAddr::V4(Ipv4Addr::new(10, 3, 0, 2));

        limiter.record_failure(ip_a, t0);
        assert_eq!(limiter.per_ip.len(), 1);
        assert_eq!(limiter.check_throttled(ip_a, t0), Some(60));

        // Capacity clamped to 1 evicts ip_a when ip_b arrives.
        limiter.record_failure(ip_b, t0 + Duration::from_secs(1));
        assert_eq!(limiter.per_ip.len(), 1);
        assert!(!limiter.per_ip.contains_key(&ip_a));
        assert!(limiter.per_ip.contains_key(&ip_b));
    }
}
