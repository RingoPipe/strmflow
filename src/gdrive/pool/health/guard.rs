use super::super::GdrivePoolClient;
use crate::gdrive::{clock_now, PoolState};
use parking_lot::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Instant;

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
        st.total_requests = st.total_requests.saturating_add(1);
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
        st.total_requests = st.total_requests.saturating_add(1);
        st.total_errors = st.total_errors.saturating_add(1);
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

impl GdrivePoolClient<'_> {
    pub fn begin_account_call(&self, account_id: &str) -> AccountCallGuard {
        {
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            st.inflight = st.inflight.saturating_add(1);
        }
        AccountCallGuard {
            pool: self.inner.pool.clone(),
            clock_offset_ns: self.inner.clock_offset_ns.clone(),
            account_id: account_id.to_string(),
            started_at: Instant::now(),
            completed: false,
        }
    }
}
