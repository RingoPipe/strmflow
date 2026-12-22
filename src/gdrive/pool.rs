use super::drive::{
    MetadataUploadSpec, ResumableUploadSpec, StreamDownloadOptions, StreamDownloadRetryPolicy,
};
use super::{AccountHealthSnapshot, AccountRuntimeState, HubInner, PoolState};
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Zero-cost borrowed client for multi-account pool scheduling, health tracking, and pooled Drive
/// operations with automatic failover.
#[derive(Clone, Copy)]
pub struct GdrivePoolClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}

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
        let now = super::clock_now(&self.clock_offset_ns);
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

/// Borrowed scheduling context shared across pooled Google Drive operations.
#[derive(Clone, Copy)]
pub struct PoolCallCtx<'a> {
    pub candidates: &'a [GoogleAccount],
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

/// Target metadata for pooled file and metadata upload operations.
#[derive(Clone, Copy)]
pub struct UploadFileRequest<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
}

/// Parameters for pooled Drive `files.copy` operations.
#[derive(Clone, Copy)]
pub struct CopyFileRequest<'a> {
    pub drive_id: &'a str,
    pub file_id: &'a str,
    pub dst_parent_id: &'a str,
    pub new_name: Option<&'a str>,
}

pub const DEFAULT_DRIVE_DENIAL_TTL: Duration = Duration::from_secs(15 * 60);
pub(in crate::gdrive) const DEFAULT_MAX_POOL_COOLDOWN_WAIT: Duration = Duration::from_secs(15);
pub(in crate::gdrive) const MAX_RATE_LIMIT_FAILOVER_HITS: usize = 2;
const SINGLE_ACCOUNT_MAX_ATTEMPTS: usize = 3;
const MAX_SINGLE_ACCOUNT_RETRIES: usize = 2;
const MAX_POOL_COOLDOWN_WAITS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gdrive) enum PoolSelectionOutcome {
    Ready(usize),
    AllCooling { earliest_until: Instant },
    Unavailable,
}

pub(in crate::gdrive) enum PoolBeginOutcome {
    Ready(usize, AccountCallGuard),
    AllCooling { earliest_until: Instant },
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolErrorKind {
    RateLimited,
    DailyQuota,
    DownloadQuota,
    AuthDead,
    DriveDenied,
    WriteDenied,
    NotFound,
    Transient,
    Fatal,
}

impl PoolErrorKind {
    /// Maps this error kind to its bounded Prometheus `kind` label value.
    pub const fn as_metric_label(self) -> &'static str {
        match self {
            Self::RateLimited => "rate_limited",
            Self::DailyQuota => "daily_quota",
            Self::DownloadQuota => "download_quota",
            Self::AuthDead => "auth_dead",
            Self::DriveDenied => "drive_denied",
            Self::WriteDenied => "write_denied",
            Self::NotFound => "not_found",
            Self::Transient => "transient",
            Self::Fatal => "fatal",
        }
    }
}

pub(in crate::gdrive) struct PooledCallOptions<'a> {
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
    pub drive_id: &'a str,
    pub max_attempt_cap: usize,
    pub require_writable: bool,
    pub record_drive_denied: bool,
    pub empty_pool_msg: &'a str,
    pub download_quota_file_id: Option<&'a str>,
    pub control: Option<&'a JobControl>,
}

pub fn classify_error(err_msg: &str) -> PoolErrorKind {
    classify_error_for_op(err_msg, false)
}

/// Classifies errors for drive-scoped calls (such as `startPageToken`, shard pulls,
/// and drive role probes) where HTTP 404 / `teamDriveFileNotFound` indicates lost drive access.
pub fn classify_drive_scoped_error(err_msg: &str) -> PoolErrorKind {
    match classify_error(err_msg) {
        PoolErrorKind::NotFound => PoolErrorKind::DriveDenied,
        other => other,
    }
}

fn is_not_found_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    low.contains("http 404") || low.contains("(404") || low.contains("teamdrivefilenotfound")
}

pub fn classify_error_for_op(err_msg: &str, require_write: bool) -> PoolErrorKind {
    let low = err_msg.to_ascii_lowercase();
    if low.contains("invalid_grant")
        || low.contains("unauthorized_client")
        || low.contains("invalid_client")
        || low.contains("token refresh failed (400")
        || low.contains("token refresh failed (401")
        || low.contains("http 401")
        || low.contains("(401")
        || low.contains("令牌刷新失败 (http 400")
        || low.contains("令牌刷新失败 (http 401")
    {
        return PoolErrorKind::AuthDead;
    }
    if low.contains("downloadquotaexceeded") {
        return PoolErrorKind::DownloadQuota;
    }
    if low.contains("dailylimitexceeded") {
        return PoolErrorKind::DailyQuota;
    }
    if low.contains("ratelimitexceeded")
        || low.contains("userratelimitexceeded")
        || low.contains("http 429")
        || low.contains("(429")
    {
        return PoolErrorKind::RateLimited;
    }
    let is_forbidden = low.contains("http 403")
        || low.contains("(403")
        || low.contains("insufficientfilepermissions");
    let is_not_found =
        low.contains("http 404") || low.contains("(404") || low.contains("teamdrivefilenotfound");
    if require_write {
        if is_forbidden {
            return PoolErrorKind::WriteDenied;
        }
        // Write HTTP 404 (missing file or expired upload session) must not poison drive state.
        if is_not_found {
            return PoolErrorKind::Fatal;
        }
    } else {
        if is_forbidden {
            return PoolErrorKind::DriveDenied;
        }
        if is_not_found {
            return PoolErrorKind::NotFound;
        }
    }
    if low.contains("http 5")
        || low.contains("(500")
        || low.contains("(502")
        || low.contains("(503")
        || low.contains("(504")
        || low.contains("timed out")
        || low.contains("timeout")
        || low.contains("connection")
        || low.contains("interrupted")
        || low.contains("unexpected eof")
        || low.contains("incomplete")
        || low.contains("reset by peer")
        || low.contains("broken pipe")
        || low.contains("network error")
        || low.contains("error sending request")
        || low.contains("网络错误")
        || low.contains("流式下载")
        || low.contains("意外到达末尾")
        || low.contains("不完整")
        || low.contains("超时")
        || low.contains("连接重置")
        || low.contains("连接断开")
    {
        return PoolErrorKind::Transient;
    }
    PoolErrorKind::Fatal
}

fn extend_cooldown_until(st: &mut AccountRuntimeState, candidate: Instant) {
    st.cooldown_until = Some(match st.cooldown_until {
        Some(existing) => existing.max(candidate),
        None => candidate,
    });
}

struct PoolSelectRequest<'a> {
    pool_key: &'a str,
    strategy: PoolScheduleStrategy,
    candidates: &'a [GoogleAccount],
    drive_id: &'a str,
    exclude_ids: &'a HashSet<String>,
    require_write: bool,
}

fn select_candidate_index_locked(
    pool: &mut PoolState,
    req: &PoolSelectRequest<'_>,
    now: Instant,
) -> PoolSelectionOutcome {
    let eligible: Vec<usize> = req
        .candidates
        .iter()
        .enumerate()
        .filter(|(_, a)| a.enabled && (!req.require_write || !a.read_only_lock))
        .filter(|(_, a)| !req.exclude_ids.contains(&a.id))
        .filter(|(_, a)| {
            let st = pool.health.get(&a.id);
            let is_dead = st.and_then(|s| s.dead_reason.as_ref()).is_some();
            let is_read_denied = !req.drive_id.is_empty()
                && st
                    .and_then(|s| s.read_denied_drives.get(req.drive_id))
                    .is_some_and(|&until| until > now);
            let is_write_denied = req.require_write
                && !req.drive_id.is_empty()
                && st
                    .and_then(|s| s.write_denied_drives.get(req.drive_id))
                    .is_some_and(|&until| until > now);
            !is_dead && !is_read_denied && !is_write_denied
        })
        .map(|(idx, _)| idx)
        .collect();

    if eligible.is_empty() {
        return PoolSelectionOutcome::Unavailable;
    }

    let healthy: Vec<usize> = eligible
        .iter()
        .copied()
        .filter(|&idx| {
            pool.health
                .get(&req.candidates[idx].id)
                .and_then(|s| s.cooldown_until)
                .map(|u| u <= now)
                .unwrap_or(true)
        })
        .collect();

    if healthy.is_empty() {
        let earliest_until = eligible
            .iter()
            .filter_map(|&idx| {
                pool.health
                    .get(&req.candidates[idx].id)
                    .and_then(|s| s.cooldown_until)
            })
            .min()
            .unwrap_or(now);
        return PoolSelectionOutcome::AllCooling { earliest_until };
    }

    let chosen_idx = match req.strategy {
        PoolScheduleStrategy::Failover => healthy[0],
        PoolScheduleStrategy::RoundRobin => {
            let cursor = pool.rr_cursors.entry(req.pool_key.to_string()).or_insert(0);
            let pos = *cursor % healthy.len();
            *cursor = (*cursor + 1) % healthy.len();
            healthy[pos]
        }
        PoolScheduleStrategy::LeastInflight => {
            let cursor = pool.rr_cursors.entry(req.pool_key.to_string()).or_insert(0);
            let start_off = *cursor % healthy.len();
            *cursor = (*cursor + 1) % healthy.len();
            let mut best_idx = healthy[start_off];
            let mut best_score = (usize::MAX, u64::MAX);
            for i in 0..healthy.len() {
                let idx = healthy[(start_off + i) % healthy.len()];
                let st = pool.health.get(&req.candidates[idx].id);
                let inflight = st.map(|s| s.inflight).unwrap_or(0);
                let lat = st.map(|s| s.avg_latency_ms as u64).unwrap_or(0);
                let score = (inflight, lat);
                if score < best_score {
                    best_score = score;
                    best_idx = idx;
                }
            }
            best_idx
        }
    };

    PoolSelectionOutcome::Ready(chosen_idx)
}

pub(in crate::gdrive) fn format_all_cooling_error(remaining: Duration) -> anyhow::Error {
    anyhow!(
        "号池内所有可用账号均处于限流冷却中（预计 {} 秒后恢复，HTTP 429 rateLimitExceeded）",
        remaining.as_secs().max(1)
    )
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

    /// Selects the best healthy account from `candidates` using the pool's scheduling strategy.
    /// Returns `None` when all eligible candidates are cooling down or unavailable.
    pub fn select_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<GoogleAccount> {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let outcome = {
            let mut pool = self.inner.pool.lock();
            select_candidate_index_locked(&mut pool, &req, now)
        };
        match outcome {
            PoolSelectionOutcome::Ready(idx) => Some(candidates[idx].clone()),
            PoolSelectionOutcome::AllCooling { .. } | PoolSelectionOutcome::Unavailable => None,
        }
    }

    /// Selects the best candidate index and increments its `inflight` counter in one lock
    /// acquisition without cloning `GoogleAccount` inside the critical section.
    pub(in crate::gdrive) fn select_and_begin_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> PoolBeginOutcome {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let idx = {
            let mut pool = self.inner.pool.lock();
            match select_candidate_index_locked(&mut pool, &req, now) {
                PoolSelectionOutcome::Ready(idx) => {
                    let st = pool.health.entry(candidates[idx].id.clone()).or_default();
                    st.inflight += 1;
                    idx
                }
                PoolSelectionOutcome::AllCooling { earliest_until } => {
                    return PoolBeginOutcome::AllCooling { earliest_until };
                }
                PoolSelectionOutcome::Unavailable => return PoolBeginOutcome::Unavailable,
            }
        };
        let guard = AccountCallGuard {
            pool: self.inner.pool.clone(),
            clock_offset_ns: self.inner.clock_offset_ns.clone(),
            account_id: candidates[idx].id.clone(),
            started_at: Instant::now(),
            completed: false,
        };
        PoolBeginOutcome::Ready(idx, guard)
    }

    pub(in crate::gdrive) fn peek_pool_selection(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> PoolSelectionOutcome {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let mut pool = self.inner.pool.lock();
        select_candidate_index_locked(&mut pool, &req, now)
    }

    pub(in crate::gdrive) async fn execute_pooled<T, F, Fut>(
        &self,
        candidates: &[GoogleAccount],
        opts: PooledCallOptions<'_>,
        mut op: F,
    ) -> Result<T>
    where
        F: FnMut(GoogleAccount) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut tried = HashSet::new();
        let mut failure_counted_accounts = HashSet::new();
        let mut download_quota_hits = 0usize;
        let mut rate_limit_hits = 0usize;
        let mut read_not_found_hits = 0usize;
        let mut first_not_found: Option<(String, String)> = None;
        let mut write_not_found_hits = 0usize;
        let mut cooldown_waits = 0usize;
        let mut same_account_retries = 0usize;
        let mut last_error_kind: Option<PoolErrorKind> = None;
        let mut attempts = 0usize;
        let max_attempts = candidates
            .len()
            .max(SINGLE_ACCOUNT_MAX_ATTEMPTS)
            .min(opts.max_attempt_cap.max(1));
        let mut last_err = anyhow!("{}", opts.empty_pool_msg);

        while attempts < max_attempts {
            if opts.control.is_some_and(JobControl::is_cancelled) {
                return Err(anyhow!("任务已取消"));
            }
            let (idx, guard) = match self.select_and_begin_from_pool(
                opts.pool_key,
                opts.strategy,
                candidates,
                opts.drive_id,
                &tried,
                opts.require_writable,
            ) {
                PoolBeginOutcome::Ready(idx, guard) => (idx, guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    let remaining = earliest_until.saturating_duration_since(self.inner.now());
                    if cooldown_waits < MAX_POOL_COOLDOWN_WAITS
                        && remaining <= self.inner.max_pool_cooldown_wait()
                    {
                        cooldown_waits += 1;
                        if !remaining.is_zero() {
                            let sleep_fut = tokio::time::sleep(remaining);
                            if let Some(ctrl) = opts.control {
                                tokio::select! {
                                    biased;
                                    _ = ctrl.cancelled() => return Err(anyhow!("任务已取消")),
                                    _ = sleep_fut => {}
                                }
                            } else {
                                sleep_fut.await;
                            }
                        }
                        continue;
                    }
                    if attempts == 0 {
                        last_err = format_all_cooling_error(remaining);
                    }
                    break;
                }
                PoolBeginOutcome::Unavailable => {
                    // Allow bounded re-selection on the same eligible account(s) after a transient
                    // or rate-limit failure when no untried candidate remains.
                    let can_retry_same = attempts > 0
                        && same_account_retries < MAX_SINGLE_ACCOUNT_RETRIES
                        && matches!(
                            last_error_kind,
                            Some(PoolErrorKind::RateLimited | PoolErrorKind::Transient)
                        );
                    if can_retry_same {
                        same_account_retries += 1;
                        tried.clear();
                        if last_error_kind == Some(PoolErrorKind::Transient) {
                            let backoff = self.inner.compute_backoff_duration(250);
                            if !backoff.is_zero() {
                                if let Some(ctrl) = opts.control {
                                    tokio::select! {
                                        biased;
                                        _ = ctrl.cancelled() => return Err(anyhow!("任务已取消")),
                                        _ = tokio::time::sleep(backoff) => {}
                                    }
                                } else {
                                    tokio::time::sleep(backoff).await;
                                }
                            }
                        }
                        continue;
                    }
                    break;
                }
            };
            attempts += 1;
            let acc_id = &candidates[idx].id;
            tried.insert(acc_id.clone());
            match op(candidates[idx].clone()).await {
                Ok(val) => {
                    guard.mark_success();
                    self.clear_drive_denial(acc_id, opts.drive_id, opts.require_writable);
                    if !opts.require_writable
                        && opts.record_drive_denied
                        && !opts.drive_id.is_empty()
                    {
                        if let Some((denied_acc_id, denied_msg)) = first_not_found {
                            if denied_acc_id != *acc_id {
                                self.record_pool_error(
                                    &denied_acc_id,
                                    opts.drive_id,
                                    PoolErrorKind::DriveDenied,
                                    opts.cooldown_base_secs,
                                    &denied_msg,
                                );
                            }
                        }
                    }
                    return Ok(val);
                }
                Err(e) => {
                    if opts.control.is_some_and(JobControl::is_cancelled) {
                        drop(guard);
                        return Err(e);
                    }
                    let msg = format!("{:#}", e);
                    let kind = classify_error_for_op(&msg, opts.require_writable);
                    last_error_kind = Some(kind);
                    // Count at most one consecutive-failure increment per account per pooled call
                    // so internal single-account retries do not self-trip the 3-failure cooldown.
                    let count_streak = failure_counted_accounts.insert(acc_id.clone());
                    guard.mark_error_with_streak(count_streak);
                    let error_drive_id = if opts.record_drive_denied {
                        opts.drive_id
                    } else {
                        ""
                    };
                    self.record_pool_error(
                        acc_id,
                        error_drive_id,
                        kind,
                        opts.cooldown_base_secs,
                        &msg,
                    );
                    last_err = e;
                    if let Some(file_id) = opts.download_quota_file_id {
                        if kind == PoolErrorKind::DownloadQuota {
                            download_quota_hits += 1;
                            if download_quota_hits >= 2 {
                                bail!(
                                    "文件 {} 触发单文件下载配额限制（已由 2 个账号确认）: {}",
                                    file_id,
                                    msg
                                );
                            }
                            continue;
                        }
                    }
                    if kind == PoolErrorKind::RateLimited {
                        rate_limit_hits += 1;
                        if rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS {
                            return Err(last_err);
                        }
                    }
                    if kind == PoolErrorKind::NotFound {
                        read_not_found_hits += 1;
                        if first_not_found.is_none() {
                            first_not_found = Some((acc_id.clone(), msg));
                        }
                        if read_not_found_hits < 2 {
                            continue;
                        }
                        return Err(last_err);
                    }
                    if opts.require_writable
                        && kind == PoolErrorKind::Fatal
                        && is_not_found_error(&msg)
                    {
                        write_not_found_hits += 1;
                        if write_not_found_hits < 2 {
                            continue;
                        }
                        return Err(last_err);
                    }
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn download_file_bytes_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_pooled_controlled(
            PoolCallCtx {
                candidates,
                pool_key,
                strategy,
                cooldown_base_secs,
            },
            drive_id,
            file_id,
            None,
        )
        .await
    }

    pub async fn download_file_bytes_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_bytes_controlled(&acc, file_id, control)
                    .await
            },
        )
        .await
    }

    pub async fn download_file_to_path_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_pooled_controlled(ctx, drive_id, file_id, target, None)
            .await
    }

    pub async fn download_file_to_path_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        target: &Path,
        control: Option<&JobControl>,
    ) -> Result<u64> {
        let policy = StreamDownloadRetryPolicy::for_pool_size(ctx.candidates.len());
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_to_path_with_options(
                        &acc,
                        file_id,
                        target,
                        StreamDownloadOptions {
                            range_header: None,
                            policy,
                            control,
                        },
                    )
                    .await
            },
        )
        .await
    }

    pub async fn download_file_stream_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_pooled_range(
            PoolCallCtx {
                candidates,
                pool_key,
                strategy,
                cooldown_base_secs,
            },
            drive_id,
            file_id,
            None,
        )
        .await
    }

    pub async fn download_file_stream_pooled_range(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        let policy = StreamDownloadRetryPolicy::for_pool_size(ctx.candidates.len());
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_stream_with_policy(&acc, file_id, range_header, policy)
                    .await
            },
        )
        .await
    }

    pub async fn list_live_folder_children_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .list_live_folder_children(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn has_any_live_child_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .has_any_live_child(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn trash_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行回收操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move { self.inner.drive().trash_file(&acc, file_id).await },
        )
        .await
    }

    pub async fn rename_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行改名操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .rename_file(&acc, file_id, new_name)
                    .await
            },
        )
        .await
    }

    pub async fn move_file_parent_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行移动操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .move_file_parent(&acc, file_id, old_parent_id, new_parent_id)
                    .await
            },
        )
        .await
    }

    pub async fn upload_metadata_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: UploadFileRequest<'_>,
        bytes: &[u8],
    ) -> Result<CloudNode> {
        self.upload_metadata_file_pooled_controlled(
            ctx,
            MetadataUploadSpec {
                drive_id: req.drive_id,
                parent_id: req.parent_id,
                existing_file_id: req.existing_file_id,
                file_name: req.file_name,
                content: bytes,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_metadata_file_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        spec: MetadataUploadSpec<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: spec.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行元数据上传",
                download_quota_file_id: None,
                control: spec.control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .upload_metadata_file_controlled(&acc, spec)
                    .await
            },
        )
        .await
    }

    pub async fn upload_file_resumable_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: UploadFileRequest<'_>,
        source_path: &Path,
    ) -> Result<CloudNode> {
        self.upload_file_resumable_pooled_controlled(
            ctx,
            ResumableUploadSpec {
                drive_id: req.drive_id,
                parent_id: req.parent_id,
                existing_file_id: req.existing_file_id,
                file_name: req.file_name,
                source_path,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_file_resumable_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        spec: ResumableUploadSpec<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: spec.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行文件上传",
                download_quota_file_id: None,
                control: spec.control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .upload_file_resumable_controlled(&acc, spec)
                    .await
            },
        )
        .await
    }

    pub async fn create_folder_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行目录创建操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .create_folder(&acc, drive_id, parent_id, name)
                    .await
            },
        )
        .await
    }

    pub async fn copy_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: CopyFileRequest<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: req.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                // Do not permanently poison dst_drive denied_drives on 403/404 from files.copy,
                // since those errors may reflect missing/unreadable source files or source drives.
                record_drive_denied: false,
                empty_pool_msg: "无可用可写账号执行文件复制操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .copy_file(
                        &acc,
                        req.drive_id,
                        req.file_id,
                        req.dst_parent_id,
                        req.new_name,
                    )
                    .await
            },
        )
        .await
    }
}
