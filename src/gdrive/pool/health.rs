use super::{GdrivePoolClient, PoolErrorKind};
use crate::gdrive::{clock_now, AccountHealthSnapshot, AccountRuntimeState, HubInner, PoolState};
use crate::models::GoogleAccount;
use parking_lot::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_DRIVE_DENIAL_TTL: Duration = Duration::from_secs(15 * 60);

/// RAII guard tracking inflight count & latency for a single account call.
pub struct AccountCallGuard {
    pub(in crate::gdrive) pool: Arc<Mutex<PoolState>>,
    pub(in crate::gdrive) clock_offset_ns: Arc<AtomicU64>,
    pub(in crate::gdrive) account_id: String,
    pub(in crate::gdrive) started_at: Instant,
    pub(in crate::gdrive) completed: bool,
}

impl AccountCallGuard {
    pub fn mark_success(mut self) {
        self.completed = true;
        let elapsed = self.started_at.elapsed();
        let ms = elapsed.as_secs_f64() * 1000.0;
        crate::metrics::record_gdrive_api_call("success", elapsed);
        let mut pool = self.pool.lock();
        let st = pool.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.consecutive_failures = 0;
        let now = clock_now(&self.clock_offset_ns);
        if st.cooldown_until.is_some_and(|u| u <= now) {
            st.cooldown_until = None;
        }
        st.dead_reason = None;
        st.avg_latency_ms = if st.avg_latency_ms <= 0.1 {
            ms
        } else {
            st.avg_latency_ms * 0.75 + ms * 0.25
        };
    }

    pub fn mark_error(self) {
        self.mark_error_with_streak(true);
    }

    pub(in crate::gdrive) fn mark_error_with_streak(mut self, count_failure_streak: bool) {
        self.completed = true;
        let elapsed = self.started_at.elapsed();
        crate::metrics::record_gdrive_api_call("error", elapsed);
        let mut pool = self.pool.lock();
        let st = pool.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.total_errors += 1;
        if count_failure_streak {
            st.consecutive_failures = st.consecutive_failures.saturating_add(1);
        }
    }
}

impl Drop for AccountCallGuard {
    fn drop(&mut self) {
        if !self.completed {
            crate::metrics::record_gdrive_api_call("aborted", self.started_at.elapsed());
            let mut pool = self.pool.lock();
            if let Some(st) = pool.health.get_mut(&self.account_id) {
                st.inflight = st.inflight.saturating_sub(1);
            }
        }
    }
}

fn extend_cooldown_until(st: &mut AccountRuntimeState, candidate: Instant) {
    st.cooldown_until = Some(match st.cooldown_until {
        Some(existing) => existing.max(candidate),
        None => candidate,
    });
}

impl HubInner {
    pub(in crate::gdrive) fn apply_retry_after_cooldown(
        &self,
        account_id: &str,
        retry_after: Duration,
    ) {
        if retry_after.is_zero() {
            return;
        }
        let deadline = self.now() + retry_after;
        let mut pool = self.pool.lock();
        let st = pool.health.entry(account_id.to_string()).or_default();
        extend_cooldown_until(st, deadline);
    }
}

impl GdrivePoolClient<'_> {
    pub fn get_account_health_snapshots(
        &self,
        accounts: &[GoogleAccount],
    ) -> Vec<AccountHealthSnapshot> {
        let pool = self.inner.pool.lock();
        let now = self.inner.now();
        accounts
            .iter()
            .map(|acc| {
                let st = pool.health.get(&acc.id);
                let cooldown_remaining_secs = st
                    .and_then(|s| s.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .map(|d| d.as_secs().max(1))
                    .unwrap_or(0);
                let dead_reason = st.and_then(|s| s.dead_reason.clone());
                let mut denied: Vec<String> = st
                    .map(|s| {
                        s.read_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                denied.sort();
                let mut write_denied: Vec<String> = st
                    .map(|s| {
                        s.write_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                write_denied.sort();
                let status = if !acc.enabled {
                    "disabled".to_string()
                } else if dead_reason.is_some() {
                    "dead".to_string()
                } else if cooldown_remaining_secs > 0 {
                    "cooling".to_string()
                } else if !denied.is_empty() {
                    "restricted".to_string()
                } else {
                    "healthy".to_string()
                };
                AccountHealthSnapshot {
                    account_id: acc.id.clone(),
                    status,
                    inflight: st.map(|s| s.inflight).unwrap_or(0),
                    total_requests: st.map(|s| s.total_requests).unwrap_or(0),
                    total_errors: st.map(|s| s.total_errors).unwrap_or(0),
                    avg_latency_ms: st.map(|s| s.avg_latency_ms.round() as u64).unwrap_or(0),
                    consecutive_failures: st.map(|s| s.consecutive_failures).unwrap_or(0),
                    cooldown_remaining_secs,
                    dead_reason,
                    denied_drives: denied,
                    write_denied_drives: write_denied,
                }
            })
            .collect()
    }

    pub fn begin_account_call(&self, account_id: &str) -> AccountCallGuard {
        {
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            st.inflight += 1;
        }
        AccountCallGuard {
            pool: self.inner.pool.clone(),
            clock_offset_ns: self.inner.clock_offset_ns.clone(),
            account_id: account_id.to_string(),
            started_at: Instant::now(),
            completed: false,
        }
    }

    #[doc(hidden)]
    pub fn set_drive_denial_ttl(&self, ttl: Duration) {
        *self.inner.drive_denial_ttl.write() = ttl;
    }

    pub fn drive_denial_ttl(&self) -> Duration {
        *self.inner.drive_denial_ttl.read()
    }

    #[doc(hidden)]
    pub fn set_max_pool_cooldown_wait(&self, wait: Duration) {
        *self.inner.max_pool_cooldown_wait.write() = wait;
    }

    pub(in crate::gdrive) fn is_account_cooling(&self, account_id: &str) -> bool {
        let now = self.inner.now();
        self.inner
            .pool
            .lock()
            .health
            .get(account_id)
            .and_then(|s| s.cooldown_until)
            .is_some_and(|until| until > now)
    }

    pub fn record_pool_error(
        &self,
        account_id: &str,
        drive_id: &str,
        kind: PoolErrorKind,
        cooldown_base_secs: u64,
        raw_err: &str,
    ) {
        crate::metrics::record_gdrive_pool_error(kind.as_metric_label());
        {
            let denial_ttl = self.drive_denial_ttl();
            let now = self.inner.now();
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            let base = cooldown_base_secs.max(5);
            match kind {
                PoolErrorKind::RateLimited => {
                    let dur = {
                        #[cfg(test)]
                        {
                            self.inner.test_rate_limit_cooldown().unwrap_or_else(|| {
                                let shift = st.consecutive_failures.saturating_sub(1).min(2);
                                let secs = (base * (1u64 << (shift * 2))).min(300);
                                Duration::from_secs(secs)
                            })
                        }
                        #[cfg(not(test))]
                        {
                            let shift = st.consecutive_failures.saturating_sub(1).min(2);
                            let secs = (base * (1u64 << (shift * 2))).min(300);
                            Duration::from_secs(secs)
                        }
                    };
                    extend_cooldown_until(st, now + dur);
                }
                PoolErrorKind::DailyQuota => {
                    extend_cooldown_until(st, now + Duration::from_secs(3600));
                }
                PoolErrorKind::DownloadQuota => {
                    extend_cooldown_until(st, now + Duration::from_secs(base * 2));
                }
                PoolErrorKind::AuthDead => {
                    st.dead_reason = Some(raw_err.chars().take(180).collect());
                }
                PoolErrorKind::DriveDenied => {
                    if !drive_id.is_empty() {
                        st.read_denied_drives.retain(|_, until| *until > now);
                        st.read_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::WriteDenied => {
                    if !drive_id.is_empty() {
                        st.write_denied_drives.retain(|_, until| *until > now);
                        st.write_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::NotFound => {}
                PoolErrorKind::Transient => {
                    if st.consecutive_failures >= 3 {
                        extend_cooldown_until(st, now + Duration::from_secs(30));
                    }
                }
                PoolErrorKind::Fatal => {}
            }
        }
        if kind == PoolErrorKind::AuthDead {
            self.inner.tokens.write().remove(account_id);
        }
    }

    pub(in crate::gdrive) fn clear_drive_denial(
        &self,
        account_id: &str,
        drive_id: &str,
        clear_write: bool,
    ) {
        if drive_id.is_empty() {
            return;
        }
        let mut pool = self.inner.pool.lock();
        if let Some(st) = pool.health.get_mut(account_id) {
            st.read_denied_drives.remove(drive_id);
            if clear_write {
                st.write_denied_drives.remove(drive_id);
            }
        }
    }
}
