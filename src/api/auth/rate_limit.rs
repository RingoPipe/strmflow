use axum::{
    extract::ConnectInfo,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::time::Instant;

pub const LOGIN_VERIFY_CONCURRENCY: usize = 4;
const LOGIN_PER_IP_WINDOW: Duration = Duration::from_secs(300);
pub(super) const LOGIN_PER_IP_MAX_FAILURES: usize = 5;
const LOGIN_BASE_LOCKOUT_SECS: u64 = 15;
const LOGIN_MAX_LOCKOUT_SECS: u64 = 900;
const LOGIN_GLOBAL_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_GLOBAL_MAX_FAILURES: usize = 30;
const LOGIN_GLOBAL_LOCKOUT_SECS: u64 = 30;
const LOGIN_MAX_TRACKED_IPS: usize = 4096;
const LOGIN_PRUNE_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub(super) struct LoginAttemptState {
    failures: VecDeque<Instant>,
    locked_until: Option<Instant>,
    last_seen: Instant,
}

impl LoginAttemptState {
    fn prune_failures(&mut self, now: Instant, window: Duration) {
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

    fn is_expired(&self, now: Instant, window: Duration) -> bool {
        let locked = self.locked_until.is_some_and(|until| until > now);
        if locked {
            return false;
        }
        self.failures
            .back()
            .is_none_or(|&latest| now.saturating_duration_since(latest) >= window)
    }
}

#[derive(Debug)]
pub struct LoginRateLimiter {
    pub(super) per_ip: HashMap<IpAddr, LoginAttemptState>,
    pub(super) global_failures: VecDeque<Instant>,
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

#[derive(Debug, Clone, Copy)]
pub(super) struct LoginRateLimits {
    pub(super) per_ip_window: Duration,
    pub(super) per_ip_max_failures: usize,
    pub(super) base_lockout_secs: u64,
    pub(super) max_lockout_secs: u64,
    pub(super) global_window: Duration,
    pub(super) global_max_failures: usize,
    pub(super) global_lockout_secs: u64,
    pub(super) max_entries: usize,
    pub(super) prune_interval: Duration,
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

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::with_limits(LoginRateLimits::default())
    }

    pub(super) fn with_limits(limits: LoginRateLimits) -> Self {
        Self {
            per_ip: HashMap::new(),
            global_failures: VecDeque::new(),
            global_locked_until: None,
            last_pruned: Instant::now(),
            per_ip_window: limits.per_ip_window,
            per_ip_max_failures: limits.per_ip_max_failures,
            base_lockout_secs: limits.base_lockout_secs,
            max_lockout_secs: limits.max_lockout_secs,
            global_window: limits.global_window,
            global_max_failures: limits.global_max_failures,
            global_lockout_secs: limits.global_lockout_secs,
            max_entries: limits.max_entries.max(1),
            prune_interval: limits.prune_interval,
        }
    }

    fn remaining_retry_after_secs(until: Instant, now: Instant) -> Option<u64> {
        if until <= now {
            return None;
        }
        let rem = until.saturating_duration_since(now);
        let secs = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
        Some(secs.max(1))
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
                    let locked_a = state_a.locked_until.is_some_and(|u| u > now);
                    let locked_b = state_b.locked_until.is_some_and(|u| u > now);
                    locked_a
                        .cmp(&locked_b)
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
            .and_then(|until| Self::remaining_retry_after_secs(until, now));

        let ip_wait = self.per_ip.get_mut(&ip).and_then(|state| {
            state.prune_failures(now, self.per_ip_window);
            state
                .locked_until
                .and_then(|until| Self::remaining_retry_after_secs(until, now))
        });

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

        let entry = self.per_ip.entry(ip).or_insert_with(|| LoginAttemptState {
            failures: VecDeque::new(),
            locked_until: None,
            last_seen: now,
        });
        entry.prune_failures(now, per_ip_window);
        entry.failures.push_back(now);
        entry.last_seen = now;

        if entry.failures.len() >= per_ip_max_failures {
            let excess = (entry.failures.len() - per_ip_max_failures).min(10) as u32;
            let lockout_secs = base_lockout_secs
                .saturating_mul(1u64 << excess)
                .min(max_lockout_secs);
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

pub(super) fn normalize_peer_ip(connect_info: Option<ConnectInfo<SocketAddr>>) -> IpAddr {
    match connect_info {
        Some(ConnectInfo(addr)) => match addr.ip() {
            IpAddr::V4(v4) => IpAddr::V4(v4),
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
        },
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    }
}

pub(super) fn login_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "登录尝试过于频繁，请稍后再试",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}
