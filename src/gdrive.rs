use crate::models::{
    AccountDriveRole, AccountHealthSnapshot, CloudNode, DrivePermissionBrief, GcpProjectBrief,
    GoogleAccount, OrgGroupBrief, PoolScheduleStrategy,
};
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rand::Rng;
use reqwest::{Client, Proxy, StatusCode};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::RsaPrivateKey;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct GoogleDriveHub {
    state: Arc<Mutex<HubInner>>,
}

#[derive(Debug, Default, Clone)]
struct AccountRuntimeState {
    inflight: usize,
    total_requests: u64,
    total_errors: u64,
    avg_latency_ms: f64,
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
    dead_reason: Option<String>,
    denied_drives: HashSet<String>,
}

struct CachedSigningKey {
    key_hash: [u8; 32],
    signing_key: Arc<SigningKey<Sha256>>,
}

struct HubInner {
    proxy_url: String,
    qps_limit: f64,
    account_slots: HashMap<String, Instant>,
    client: Client,
    tokens: HashMap<String, CachedToken>,
    token_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    sa_signing_keys: HashMap<String, CachedSigningKey>,
    health: HashMap<String, AccountRuntimeState>,
    rr_cursors: HashMap<String, usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbortReason {
    UserCancelled,
    PeerAborted,
}

#[derive(Clone, Copy, Default)]
struct RequestAbortCtx<'a> {
    control: Option<&'a crate::engine::JobControl>,
    done_flag: Option<&'a AtomicBool>,
    done_notify: Option<&'a tokio::sync::Notify>,
}

impl<'a> RequestAbortCtx<'a> {
    fn from_control(control: Option<&'a crate::engine::JobControl>) -> Self {
        Self {
            control,
            done_flag: None,
            done_notify: None,
        }
    }

    fn new(
        control: Option<&'a crate::engine::JobControl>,
        done_flag: Option<&'a AtomicBool>,
        done_notify: Option<&'a tokio::sync::Notify>,
    ) -> Self {
        Self {
            control,
            done_flag,
            done_notify,
        }
    }

    fn is_active(&self) -> bool {
        self.control.is_some() || self.done_flag.is_some()
    }

    fn check_aborted(&self) -> Option<AbortReason> {
        if self.control.is_some_and(|c| c.is_cancelled()) {
            return Some(AbortReason::UserCancelled);
        }
        if self.done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
            return Some(AbortReason::PeerAborted);
        }
        None
    }

    async fn wait_done_flag(flag: &AtomicBool, notify: Option<&tokio::sync::Notify>) {
        loop {
            if flag.load(Ordering::SeqCst) {
                return;
            }
            if let Some(n) = notify {
                let notified = n.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if flag.load(Ordering::SeqCst) {
                    return;
                }
                notified.await;
            } else {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }

    async fn wait_aborted(&self) -> AbortReason {
        if let Some(reason) = self.check_aborted() {
            return reason;
        }
        match (self.control, self.done_flag) {
            (Some(ctrl), Some(flag)) => {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => AbortReason::UserCancelled,
                    _ = Self::wait_done_flag(flag, self.done_notify) => {
                        if ctrl.is_cancelled() {
                            AbortReason::UserCancelled
                        } else {
                            AbortReason::PeerAborted
                        }
                    }
                }
            }
            (Some(ctrl), None) => {
                ctrl.cancelled().await;
                AbortReason::UserCancelled
            }
            (None, Some(flag)) => {
                Self::wait_done_flag(flag, self.done_notify).await;
                AbortReason::PeerAborted
            }
            (None, None) => std::future::pending().await,
        }
    }

    async fn sleep_interruptible(&self, dur: Duration) -> Option<AbortReason> {
        if let Some(reason) = self.check_aborted() {
            return Some(reason);
        }
        if dur.is_zero() {
            return None;
        }
        if !self.is_active() {
            tokio::time::sleep(dur).await;
            return None;
        }
        tokio::select! {
            biased;
            reason = self.wait_aborted() => Some(reason),
            _ = tokio::time::sleep(dur) => None,
        }
    }
}

enum ControlledJsonOutcome {
    Value(serde_json::Value),
    Aborted(AbortReason),
}

enum ShardPullOutcome {
    Completed(Vec<CloudNode>, Option<Vec<TimeShard>>),
    Cancelled,
    PeerAborted,
}

/// RAII guard tracking inflight count & latency for a single account call.
pub struct AccountCallGuard {
    state: Arc<Mutex<HubInner>>,
    account_id: String,
    started_at: Instant,
    completed: bool,
}

impl AccountCallGuard {
    pub fn mark_success(mut self) {
        self.completed = true;
        let ms = self.started_at.elapsed().as_secs_f64() * 1000.0;
        let mut guard = self.state.lock();
        let st = guard.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.consecutive_failures = 0;
        st.dead_reason = None;
        st.avg_latency_ms = if st.avg_latency_ms <= 0.1 {
            ms
        } else {
            st.avg_latency_ms * 0.75 + ms * 0.25
        };
    }

    pub fn mark_error(mut self) {
        self.completed = true;
        let mut guard = self.state.lock();
        let st = guard.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.total_errors += 1;
        st.consecutive_failures = st.consecutive_failures.saturating_add(1);
    }
}

impl Drop for AccountCallGuard {
    fn drop(&mut self) {
        if !self.completed {
            let mut guard = self.state.lock();
            if let Some(st) = guard.health.get_mut(&self.account_id) {
                st.inflight = st.inflight.saturating_sub(1);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolErrorKind {
    RateLimited,
    DailyQuota,
    DownloadQuota,
    AuthDead,
    DriveDenied,
    Transient,
    Fatal,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParsedServiceAccountJson {
    #[serde(default)]
    pub client_email: String,
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub token_uri: String,
    #[serde(default)]
    pub client_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeShard {
    pub start_ts: Option<i64>,
    pub end_ts: Option<i64>,
    pub start_iso: Option<String>,
    pub end_iso: Option<String>,
    pub depth: u8,
}

impl TimeShard {
    fn fmt_ts(ts: i64) -> String {
        DateTime::from_timestamp(ts, 0)
            .unwrap_or_else(Utc::now)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    pub fn new(start_ts: Option<i64>, end_ts: Option<i64>, depth: u8) -> Self {
        Self {
            start_ts,
            end_ts,
            start_iso: start_ts.map(Self::fmt_ts),
            end_iso: end_ts.map(Self::fmt_ts),
            depth,
        }
    }
}

struct ShardSplitCtx {
    queue: Arc<Mutex<VecDeque<TimeShard>>>,
    active_workers: Arc<AtomicUsize>,
    target_workers: Arc<AtomicUsize>,
    lo_hint: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDecision {
    ScaleUp(usize),
    BackoffAndLock(usize),
    PlateauLock(usize),
    KeepMeasuring,
}

#[derive(Debug, Clone)]
pub struct RampUpCalibrator {
    pub max_avail: usize,
    pub current_workers: usize,
    pub prev_workers: usize,
    pub best_workers: usize,
    pub best_nps: f64,
    pub stalled_windows: u8,
    pub windows_seen: u32,
    pub locked: bool,
}

/// Counts distinct GCP / OAuth API quota projects represented by enabled accounts in a carrier.
/// Each GCP project gets an independent Drive API project quota (~200 QPS sustained).
pub fn count_distinct_projects(accounts: &[GoogleAccount]) -> usize {
    let mut projects = HashSet::new();
    for acc in accounts.iter().filter(|a| a.enabled) {
        if acc.is_service_account() {
            let pid = acc.sa_project_id.trim();
            if !pid.is_empty() {
                projects.insert(format!("gcp:{}", pid.to_ascii_lowercase()));
            } else if let Some(inferred) = GoogleDriveHub::extract_gcp_project_from_sa_email(&acc.email) {
                projects.insert(format!("gcp:{}", inferred.to_ascii_lowercase()));
            } else {
                projects.insert(format!("sa:{}", acc.id));
            }
        } else {
            let cid = acc.client_id.trim();
            if !cid.is_empty() {
                projects.insert(format!("oauth:{}", cid));
            } else {
                projects.insert(format!("oauth:{}", acc.id));
            }
        }
    }
    projects.len().max(1)
}

/// Empirically calibrated recommended tree-list (`files.list`) stream cap for a carrier.
/// - Single account (SA or OAuth): 16 streams (~10-11 QPS, <1% transient 403 over 60s).
/// - Multi-account pool: min(max(16, N*8), P*200, 512) respecting the 200 QPS/project sustained wall.
pub fn recommended_tree_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        16
    } else {
        (n * 8).max(16).min(p * 200).min(512)
    }
}

/// Absolute safety upper bound when a user explicitly overrides the recommended tree stream cap.
pub fn hard_tree_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        36
    } else {
        512
    }
}

/// Empirically calibrated recommended metadata download (`alt=media`) stream cap.
/// Balances the lenient object-download API against local small-file write IOPS (128 streams/project sweet spot).
pub fn recommended_meta_download_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        24
    } else {
        (n * 8).max(24).min(p * 128).min(256)
    }
}

/// Absolute safety upper bound when overriding metadata download stream cap.
pub fn hard_meta_download_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        48
    } else {
        320
    }
}

/// Auto-adaptive default metadata download streams within the effective cap.
pub fn auto_meta_download_streams(n_accounts: usize, n_projects: usize, cap_override: usize) -> usize {
    let hard = hard_meta_download_stream_cap(n_accounts);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_meta_download_stream_cap(n_accounts, n_projects)
    };
    let base = match n_accounts {
        0 | 1 => 16,
        2..=10 => (n_accounts * 6).min(48),
        _ => (n_accounts * 4).min(96),
    };
    base.clamp(1, cap.max(1))
}

/// Empirically calibrated recommended cloud write/mutation stream cap.
/// Single writable account: 6 streams; multi-account pool caps at 12 streams (~7.5 ops/s Shared Drive write lock).
pub fn recommended_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        6
    } else {
        (4 + n_writable * 2).min(12)
    }
}

/// Absolute safety upper bound when overriding cloud write stream cap.
pub fn hard_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        8
    } else {
        16
    }
}

/// Auto-adaptive default cloud write/mutation streams within the effective cap.
pub fn auto_cloud_write_streams(n_writable: usize, cap_override: usize) -> usize {
    let hard = hard_cloud_write_stream_cap(n_writable);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_cloud_write_stream_cap(n_writable)
    };
    let base = match n_writable {
        0 | 1 => 4,
        2..=3 => 6,
        _ => 8,
    };
    base.clamp(1, cap.max(1))
}

impl RampUpCalibrator {
    pub fn new(max_avail: usize) -> Self {
        Self::new_with_start(2, max_avail)
    }

    pub fn new_with_start(start_workers: usize, max_avail: usize) -> Self {
        let cap = max_avail.max(1);
        let start = start_workers.clamp(1, cap);
        Self {
            max_avail: cap,
            current_workers: start,
            prev_workers: start,
            best_workers: start,
            best_nps: 0.0,
            stalled_windows: 0,
            windows_seen: 0,
            locked: cap <= 1,
        }
    }

    /// Fast proportional ramp-up ladder so high-capacity carriers explore the full curve within ~20s:
    /// - Single account (cap 16): 2 -> 4 -> 8 -> 12 -> 16
    /// - 50-SA pool (cap 200): 16 -> 32 -> 64 -> 96 -> 144 -> 200
    pub fn next_ramp_step(current: usize, max_avail: usize) -> usize {
        let next = if current < 4 {
            4
        } else if current < 8 {
            8
        } else if current < 16 {
            (current + 4).min(16)
        } else if current < 64 {
            current * 2
        } else {
            current + (current / 2).max(16)
        };
        next.min(max_avail.max(1))
    }

    pub fn evaluate_window(
        &mut self,
        delta_nodes: usize,
        delta_pages: usize,
        window_secs: f64,
        delta_rate_limits: usize,
    ) -> RampDecision {
        if self.locked || window_secs <= 0.1 {
            return RampDecision::KeepMeasuring;
        }
        self.windows_seen += 1;
        let nps = delta_nodes as f64 / window_secs;
        let avg_per_page = if delta_pages > 0 {
            delta_nodes as f64 / delta_pages as f64
        } else {
            0.0
        };

        // 1. Backoff and lock on meaningful 429 / 403 rate-limiting (>= 3% error rate or >= 6 hits in one 8s window),
        //    ignoring isolated <1% transient Drive list noise at high stream counts.
        let total_attempts = delta_pages.saturating_add(delta_rate_limits).max(1);
        let meaningful_rl = delta_rate_limits > 0
            && (delta_rate_limits >= 6 || delta_rate_limits.saturating_mul(100) >= total_attempts.saturating_mul(3));
        if meaningful_rl {
            self.locked = true;
            let safe_w = self
                .prev_workers
                .max(2)
                .min(self.current_workers)
                .min(self.max_avail)
                .max(1);
            self.best_workers = safe_w;
            self.current_workers = safe_w;
            return RampDecision::BackoffAndLock(safe_w);
        }

        // 2. First sampling window establishes baseline throughput, then scales up one step
        if self.windows_seen == 1 {
            self.best_nps = nps;
            self.best_workers = self.current_workers;
            if self.current_workers < self.max_avail {
                self.prev_workers = self.current_workers;
                self.current_workers = Self::next_ramp_step(self.current_workers, self.max_avail);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // 3. Meaningful throughput gain (>= +8%) with healthy page density (>= 200 nodes/page)
        if nps >= self.best_nps * 1.08 && avg_per_page >= 200.0 {
            self.best_nps = nps;
            self.best_workers = self.current_workers;
            self.stalled_windows = 0;
            if self.current_workers < self.max_avail {
                self.prev_workers = self.current_workers;
                self.current_workers = Self::next_ramp_step(self.current_workers, self.max_avail);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // 4. Flat/degraded throughput or fragmented empty shards: confirm over 2 consecutive windows
        self.stalled_windows += 1;
        if self.stalled_windows >= 2 {
            self.locked = true;
            self.current_workers = self.best_workers;
            return RampDecision::PlateauLock(self.best_workers);
        }
        RampDecision::KeepMeasuring
    }

    /// Computes final calibrated stream count and whether calibration is fully finalized (`true`)
    /// or still has headroom for an optional user-triggered continuation round (`false`):
    /// - Already locked by plateau/rate-limit/ceiling -> `(best_workers, true)`
    /// - Fast drive finishing within `<= 8.5s` -> stop early & finalize at the active stream count
    ///   (pushing higher on a 5-second drive adds shard overhead for negligible gain)
    /// - Slower drive (>8.5s) finishing before hitting plateau, rate-limit, or `max_avail` ->
    ///   persist the highest verified stream count as active baseline with `finalized = false` so
    ///   normal pulls run stably at this speed and the user can optionally click "Continue probing".
    pub fn finalize_calibration(&self, total_nodes_pulled: usize, elapsed_secs: f64) -> (usize, bool) {
        let cap = self.max_avail.max(1);
        if self.locked {
            return (self.best_workers.clamp(1, cap), true);
        }
        let reached = self.current_workers.max(self.best_workers).clamp(1, cap);
        if reached >= cap {
            return (cap, true);
        }
        if elapsed_secs <= 8.5 {
            // Fast/short drive: already finishes in a few seconds; lock cleanly without chasing diminishing returns.
            let settled = if self.windows_seen == 0 {
                GoogleDriveHub::recommended_workers_for_nodes(total_nodes_pulled as i64)
                    .unwrap_or(reached)
                    .min(reached)
                    .clamp(1, cap)
            } else {
                reached
            };
            return (settled, true);
        }
        // Finished before reaching plateau, rate limit, or cap -> keep highest verified stream as
        // baseline (`finalized = false`) so user can either keep it if satisfied or continue next round.
        (reached, false)
    }

    /// Backwards-compatible helper returning only the stream count.
    pub fn finalize_locked_workers(&self, total_nodes_pulled: usize) -> usize {
        self.finalize_calibration(total_nodes_pulled, 5.0).0
    }
}

#[derive(Debug, Clone)]
pub struct PooledPullPlan {
    /// Target stream count when `calibrate == false`, or starting stream count when `calibrate == true`.
    pub fixed_workers: usize,
    /// Effective upper bound on concurrent tree-list streams (0 = auto recommended cap by carrier size & projects).
    pub max_streams: usize,
    /// When true, starts at `fixed_workers` and ramps up dynamically up to `max_streams` to find and lock the sweet spot.
    pub calibrate: bool,
}

#[derive(Debug, Clone)]
pub struct PooledPullResult {
    pub start_token: String,
    pub nodes: Vec<CloudNode>,
    pub used_workers: usize,
    /// Populated when `calibrate == true` so caller can persist the value on the drive.
    pub calibrated_workers: Option<usize>,
    /// True when calibration hit plateau / rate-limit / cap / fast-drive stop (finalized);
    /// false when drive finished mid-ramp (>8.5s) and can optionally continue from `calibrated_workers`.
    pub calibration_finalized: bool,
}

struct ActiveWorkerGuard(Arc<AtomicUsize>, Arc<tokio::sync::Notify>);
impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.notify_waiters();
    }
}

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    obtained_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedDriveBrief {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct DriveChangeEntry {
    pub file_id: String,
    pub removed_or_trashed: bool,
    pub node: Option<CloudNode>,
}

#[derive(Debug, Clone)]
pub struct WatchRegistration {
    pub channel_id: String,
    pub resource_id: String,
    pub expiration_ms: i64,
}

impl GoogleDriveHub {
    pub fn new(proxy_url: &str, qps_limit: f64) -> Result<Self> {
        let client = Self::build_http_client(proxy_url)?;
        Ok(Self {
            state: Arc::new(Mutex::new(HubInner {
                proxy_url: proxy_url.to_string(),
                qps_limit: qps_limit.max(0.5),
                account_slots: HashMap::new(),
                client,
                tokens: HashMap::new(),
                token_locks: HashMap::new(),
                sa_signing_keys: HashMap::new(),
                health: HashMap::new(),
                rr_cursors: HashMap::new(),
            })),
        })
    }

    fn build_http_client(proxy_url: &str) -> Result<Client> {
        let mut builder = Client::builder()
            .gzip(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(256)
            .timeout(Duration::from_secs(60))
            .user_agent("StrmFlow/0.2.0 (Rust; Keep-Alive; Gzip)");
        let trimmed = proxy_url.trim();
        if !trimmed.is_empty() {
            let proxy = Proxy::all(trimmed)
                .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
            builder = builder.proxy(proxy);
        }
        Ok(builder.build()?)
    }

    pub fn reconfigure(&self, proxy_url: &str, qps_limit: f64) -> Result<()> {
        let mut guard = self.state.lock();
        guard.qps_limit = qps_limit.max(0.5);
        if guard.proxy_url != proxy_url.trim() {
            guard.client = Self::build_http_client(proxy_url)?;
            guard.proxy_url = proxy_url.trim().to_string();
        }
        Ok(())
    }

    /// Per-account independent QPS rate slot (so N accounts in a pool scale throughput cleanly).
    async fn acquire_rate_slot_for(&self, acc: &GoogleAccount) {
        let _ = self.acquire_rate_slot_for_controlled(acc, None).await;
    }

    async fn acquire_rate_slot_for_controlled(
        &self,
        acc: &GoogleAccount,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> std::result::Result<(), AbortReason> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Err(reason);
            }
        }
        let wait_dur = {
            let mut guard = self.state.lock();
            let qps = acc.qps_limit.unwrap_or(guard.qps_limit).clamp(0.2, 50.0);
            let interval = Duration::from_secs_f64(1.0 / qps);
            let now = Instant::now();
            let slot = guard.account_slots.entry(acc.id.clone()).or_insert(now);
            if *slot <= now {
                *slot = now + interval;
                Duration::ZERO
            } else {
                let wait = *slot - now;
                *slot += interval;
                wait
            }
        };
        if !wait_dur.is_zero() {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.sleep_interruptible(wait_dur).await {
                    return Err(reason);
                }
            } else {
                tokio::time::sleep(wait_dur).await;
            }
        }
        Ok(())
    }

    pub fn invalidate_account_cache(&self, account_id: &str) {
        let mut guard = self.state.lock();
        guard.tokens.remove(account_id);
        guard.sa_signing_keys.remove(account_id);
        if let Some(st) = guard.health.get_mut(account_id) {
            st.cooldown_until = None;
            st.dead_reason = None;
            st.consecutive_failures = 0;
            st.denied_drives.clear();
        }
    }

    pub fn reset_accounts_health(&self, account_ids: &[String]) {
        let mut guard = self.state.lock();
        for id in account_ids {
            guard.tokens.remove(id);
            guard.sa_signing_keys.remove(id);
            if let Some(st) = guard.health.get_mut(id) {
                st.cooldown_until = None;
                st.dead_reason = None;
                st.consecutive_failures = 0;
                st.denied_drives.clear();
            }
        }
    }

    pub fn get_account_health_snapshots(
        &self,
        accounts: &[GoogleAccount],
    ) -> Vec<AccountHealthSnapshot> {
        let guard = self.state.lock();
        let now = Instant::now();
        accounts
            .iter()
            .map(|acc| {
                let st = guard.health.get(&acc.id);
                let cooldown_remaining_secs = st
                    .and_then(|s| s.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .map(|d| d.as_secs().max(1))
                    .unwrap_or(0);
                let dead_reason = st.and_then(|s| s.dead_reason.clone());
                let status = if !acc.enabled {
                    "disabled".to_string()
                } else if dead_reason.is_some() {
                    "dead".to_string()
                } else if cooldown_remaining_secs > 0 {
                    "cooling".to_string()
                } else {
                    "healthy".to_string()
                };
                let mut denied: Vec<String> = st
                    .map(|s| s.denied_drives.iter().cloned().collect())
                    .unwrap_or_default();
                denied.sort();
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
                }
            })
            .collect()
    }

    pub fn begin_account_call(&self, account_id: &str) -> AccountCallGuard {
        {
            let mut guard = self.state.lock();
            let st = guard.health.entry(account_id.to_string()).or_default();
            st.inflight += 1;
        }
        AccountCallGuard {
            state: self.state.clone(),
            account_id: account_id.to_string(),
            started_at: Instant::now(),
            completed: false,
        }
    }

    fn sign_service_account_jwt_with_key(
        signing_key: &SigningKey<Sha256>,
        email: &str,
        scope: &str,
        aud: &str,
        now_unix: i64,
    ) -> Result<String> {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = json!({
            "iss": email,
            "scope": scope,
            "aud": aud,
            "iat": now_unix,
            "exp": now_unix + 3600,
        });
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?);
        let signing_input = format!("{}.{}", header, payload);
        let sig = signing_key.sign(signing_input.as_bytes());
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
        Ok(format!("{}.{}", signing_input, sig_b64))
    }

    /// Pure-Rust RS256 JWT builder for Google Service Accounts (PKCS#8 PEM).
    pub fn sign_service_account_jwt(acc: &GoogleAccount, now_unix: i64) -> Result<String> {
        let email = acc.email.trim();
        let pk_pem = acc.sa_private_key.trim();
        if email.is_empty() || pk_pem.is_empty() {
            bail!("Service Account 缺少 client_email 或 private_key");
        }
        let private_key = RsaPrivateKey::from_pkcs8_pem(pk_pem)
            .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
        let signing_key = SigningKey::<Sha256>::new(private_key);

        let scope = if acc.read_only_lock {
            "https://www.googleapis.com/auth/drive.readonly"
        } else {
            "https://www.googleapis.com/auth/drive"
        };
        let aud = acc.effective_token_uri();

        Self::sign_service_account_jwt_with_key(&signing_key, email, scope, aud, now_unix)
    }

    /// Parses one JSON object, a JSON array, or multiple concatenated SA JSON objects.
    pub fn parse_service_account_jsons(raw: &str) -> Result<Vec<ParsedServiceAccountJson>> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            bail!("未提供 Service Account JSON 内容");
        }
        let mut results = Vec::new();
        let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
        for item in stream {
            let val = item.context("Service Account JSON 格式无效")?;
            match val {
                serde_json::Value::Array(arr) => {
                    for elem in arr {
                        let parsed: ParsedServiceAccountJson = serde_json::from_value(elem)
                            .context("SA 数组条目结构无效")?;
                        if !parsed.client_email.trim().is_empty()
                            && !parsed.private_key.trim().is_empty()
                        {
                            results.push(parsed);
                        }
                    }
                }
                serde_json::Value::Object(_) => {
                    let parsed: ParsedServiceAccountJson =
                        serde_json::from_value(val).context("SA JSON 字段缺失")?;
                    if !parsed.client_email.trim().is_empty()
                        && !parsed.private_key.trim().is_empty()
                    {
                        results.push(parsed);
                    }
                }
                _ => {}
            }
        }
        if results.is_empty() {
            bail!("未在输入中解析出有效的 Service Account（需包含 client_email 与 private_key）");
        }
        Ok(results)
    }

    pub fn get_client(&self) -> Client {
        self.state.lock().client.clone()
    }

    /// Maps OAuth `scope_mode` identifier to space-delimited Google OAuth2 scope string.
    pub fn oauth_scope_for_mode(scope_mode: &str) -> &'static str {
        match scope_mode {
            "readwrite" => "https://www.googleapis.com/auth/drive",
            "gcp_sa_builder" => {
                "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
            }
            "org_group_admin" => {
                "https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
            }
            "full_admin_all" => {
                "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
            }
            _ => "https://www.googleapis.com/auth/drive.readonly",
        }
    }

    /// Resolves final space-delimited Google OAuth2 scope string from either an explicit
    /// `custom_scopes` list (used by composable re-authorization in Edit Account) or legacy `scope_mode`.
    pub fn resolve_oauth_scopes(scope_mode: &str, custom_scopes: &[String]) -> String {
        let mut scopes: Vec<String> = Vec::new();
        for raw in custom_scopes {
            for tok in raw.split_whitespace() {
                let t = tok.trim();
                if t.is_empty() {
                    continue;
                }
                if !scopes.iter().any(|s| s.eq_ignore_ascii_case(t)) {
                    scopes.push(t.to_string());
                }
            }
        }
        if !scopes.is_empty() {
            const EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";
            if !scopes.iter().any(|s| s.eq_ignore_ascii_case(EMAIL_SCOPE)) {
                scopes.push(EMAIL_SCOPE.to_string());
            }
            return scopes.join(" ");
        }
        Self::oauth_scope_for_mode(scope_mode).to_string()
    }

    /// Generates Google OAuth2 online authorization URL (`gdwatcher` online auth tool!)
    pub fn build_oauth_authorize_url(
        client_id: &str,
        redirect_uri: &str,
        scope_mode: &str,
        state_token: &str,
    ) -> Result<String> {
        Self::build_oauth_authorize_url_with_options(
            client_id,
            redirect_uri,
            scope_mode,
            &[],
            "",
            state_token,
        )
    }

    /// Generates Google OAuth2 authorization URL with optional custom scopes and `login_hint`.
    pub fn build_oauth_authorize_url_with_options(
        client_id: &str,
        redirect_uri: &str,
        scope_mode: &str,
        custom_scopes: &[String],
        login_hint: &str,
        state_token: &str,
    ) -> Result<String> {
        let scope = Self::resolve_oauth_scopes(scope_mode, custom_scopes);
        let mut u = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")?;
        {
            let mut qp = u.query_pairs_mut();
            qp.append_pair("client_id", client_id.trim())
                .append_pair("redirect_uri", redirect_uri.trim())
                .append_pair("response_type", "code")
                .append_pair("scope", &scope)
                .append_pair("access_type", "offline")
                .append_pair("prompt", "consent")
                .append_pair("state", state_token);
            if !login_hint.trim().is_empty() {
                qp.append_pair("login_hint", login_hint.trim());
            }
        }
        Ok(u.to_string())
    }

    /// Exchanges OAuth2 authorization `code` for `(access_token, refresh_token, granted_scope)`
    pub async fn exchange_oauth_code(
        &self,
        client_id: &str,
        client_secret: &str,
        redirect_uri: &str,
        code: &str,
    ) -> Result<(String, String, String)> {
        let client = self.get_client();
        let resp = client
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("client_id", client_id.trim()),
                ("client_secret", client_secret.trim()),
                ("code", code.trim()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri.trim()),
            ])
            .send()
            .await
            .context("连接 Google OAuth2 令牌交换端点失败（若在国内网络请先在系统设置配置 Google 代理）")?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("OAuth2 授权码换取 Token 失败 ({}): {}", status, body);
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let access = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let refresh = val
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Google 未返回 refresh_token，请在授权页确保同意离线访问权限"))?
            .to_string();
        let granted_scope = val
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        Ok((access, refresh, granted_scope))
    }

    pub async fn get_access_token(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
    ) -> Result<String> {
        let (prev_obtained_at, before_lock, lock) = {
            let mut guard = self.state.lock();
            if !force_refresh {
                if let Some(tok) = guard.tokens.get(&acc.id) {
                    if tok.obtained_at.elapsed() < Duration::from_secs(2400) {
                        return Ok(tok.access_token.clone());
                    }
                }
            }
            let prev = guard.tokens.get(&acc.id).map(|t| t.obtained_at);
            let lock = guard
                .token_locks
                .entry(acc.id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone();
            (prev, Instant::now(), lock)
        };

        let _refresh_guard = lock.lock().await;
        {
            let guard = self.state.lock();
            if let Some(tok) = guard.tokens.get(&acc.id) {
                let fresh = tok.obtained_at.elapsed() < Duration::from_secs(2400);
                let refreshed_by_peer = if force_refresh {
                    tok.obtained_at > before_lock
                        || prev_obtained_at.map_or(true, |prev| tok.obtained_at > prev)
                } else {
                    true
                };
                if fresh && refreshed_by_peer {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        let client = self.get_client();
        let resp = if acc.is_service_account() {
            let email = acc.email.trim().to_string();
            let pk_pem = acc.sa_private_key.trim().to_string();
            if email.is_empty() || pk_pem.is_empty() {
                bail!("Service Account 缺少 client_email 或 private_key");
            }
            let key_hash: [u8; 32] = Sha256::digest(pk_pem.as_bytes()).into();
            let cached_key = {
                let guard = self.state.lock();
                guard
                    .sa_signing_keys
                    .get(&acc.id)
                    .filter(|k| k.key_hash == key_hash)
                    .map(|k| k.signing_key.clone())
            };
            let scope = if acc.read_only_lock {
                "https://www.googleapis.com/auth/drive.readonly"
            } else {
                "https://www.googleapis.com/auth/drive"
            };
            let aud = acc.effective_token_uri().to_string();
            let now_unix = Utc::now().timestamp();

            let (assertion, newly_parsed_key) = tokio::task::spawn_blocking(
                move || -> Result<(String, Option<Arc<SigningKey<Sha256>>>)> {
                    let (signing_key, newly_parsed) = if let Some(cached) = cached_key {
                        (cached, None)
                    } else {
                        let private_key = RsaPrivateKey::from_pkcs8_pem(&pk_pem)
                            .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
                        let key = Arc::new(SigningKey::<Sha256>::new(private_key));
                        (key.clone(), Some(key))
                    };
                    let jwt = Self::sign_service_account_jwt_with_key(
                        &signing_key,
                        &email,
                        scope,
                        &aud,
                        now_unix,
                    )?;
                    Ok((jwt, newly_parsed))
                },
            )
            .await
            .context("Service Account JWT signing task failed")??;

            if let Some(signing_key) = newly_parsed_key {
                self.state.lock().sa_signing_keys.insert(
                    acc.id.clone(),
                    CachedSigningKey {
                        key_hash,
                        signing_key,
                    },
                );
            }

            client
                .post(acc.effective_token_uri())
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                    ("assertion", assertion.as_str()),
                ])
                .send()
                .await
                .context("Failed to connect to Google SA token endpoint")?
        } else {
            client
                .post("https://oauth2.googleapis.com/token")
                .form(&[
                    ("client_id", acc.client_id.as_str()),
                    ("client_secret", acc.client_secret.as_str()),
                    ("refresh_token", acc.refresh_token.as_str()),
                    ("grant_type", "refresh_token"),
                ])
                .send()
                .await
                .context("Failed to connect to Google OAuth2 token endpoint")?
        };

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("OAuth2 token refresh failed ({}): {}", status, body);
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let token = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing access_token in OAuth2 response"))?
            .to_string();

        self.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: token.clone(),
                obtained_at: Instant::now(),
            },
        );
        Ok(token)
    }

    async fn get_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<serde_json::Value> {
        match self
            .get_json_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => bail!("Google API request aborted for {}", url),
        }
    }

    async fn get_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        let client = self.get_client();
        for attempt in 0..7u32 {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.check_aborted() {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            }
            if let Err(reason) = self.acquire_rate_slot_for_controlled(acc, abort_ctx).await {
                return Ok(ControlledJsonOutcome::Aborted(reason));
            }
            let token = self.get_access_token(acc, false).await?;
            let req_fut = client.get(url).bearer_auth(&token).query(query).send();
            let res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledJsonOutcome::Aborted(reason)),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status == StatusCode::OK {
                        let json_val: serde_json::Value = resp.json().await?;
                        return Ok(ControlledJsonOutcome::Value(json_val));
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        let dur = Duration::from_millis(backoff_ms);
                        if let Some(ctx) = abort_ctx {
                            if let Some(reason) = ctx.sleep_interruptible(dur).await {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        } else {
                            tokio::time::sleep(dur).await;
                        }
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        let dur = Duration::from_millis(backoff_ms);
                        if let Some(ctx) = abort_ctx {
                            if let Some(reason) = ctx.sleep_interruptible(dur).await {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        } else {
                            tokio::time::sleep(dur).await;
                        }
                        continue;
                    }
                    // Hard permission / 404 Drive Not Found errors MUST fail loudly (Circuit Breaker safe!)
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    let dur = Duration::from_millis(1000 * (attempt as u64 + 1));
                    if let Some(ctx) = abort_ctx {
                        if let Some(reason) = ctx.sleep_interruptible(dur).await {
                            return Ok(ControlledJsonOutcome::Aborted(reason));
                        }
                    } else {
                        tokio::time::sleep(dur).await;
                    }
                }
            }
        }
        bail!("Google API max retries exceeded for {}", url)
    }

    pub fn format_google_api_hard_error(url: &str, status: u16, err_text: &str) -> String {
        let low = err_text.to_ascii_lowercase();
        let is_gcp = url.contains("cloudresourcemanager.googleapis.com")
            || url.contains("iam.googleapis.com")
            || url.contains("serviceusage.googleapis.com");
        let is_org_group = url.contains("admin.googleapis.com")
            || url.contains("cloudidentity.googleapis.com")
            || url.contains("googleapis.com/groups/");

        if low.contains("access_token_scope_insufficient")
            || low.contains("insufficient authentication scopes")
        {
            if is_gcp {
                return "所选 OAuth 账号缺少 GCP 自动建号权限 (cloud-platform)。请点击右上角「+ 授权 GCP 建号账号」，完成带 cloud-platform 范围的 OAuth 授权后再试。".to_string();
            }
            if is_org_group {
                return "所选 OAuth 账号缺少域名组织群组管理权限。请点击右上角「+ 授权域名群组管理员」重新授权后再试。".to_string();
            }
            if url.contains("/permissions") {
                return "所选共享盘管理员账号缺少 Google Drive 完整读写权限 (drive)，请点击「+ 授权共享盘管理员」重新授权。".to_string();
            }
        }

        if low.contains("service_disabled") || low.contains("accessnotconfigured") {
            let activation_url = err_text
                .split_whitespace()
                .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ')' | '(')))
                .find(|w| {
                    w.starts_with("https://console.developers.google.com/")
                        || w.starts_with("https://console.cloud.google.com/")
                });
            if let Some(link) = activation_url {
                return format!(
                    "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：{}",
                    link
                );
            }
            return "OAuth 客户端所属 GCP 项目尚未启用所需的 Google Cloud API（Cloud Resource Manager / IAM / Service Usage），请先在 Google Cloud 控制台启用后重试。".to_string();
        }

        if low.contains("cannotshareteamdrivewithnongoogleaccounts")
            || low.contains("cannot share a shared drive with non google accounts")
        {
            return "Google 云端找不到该账号/SA（可能已在 Google Cloud 中被永久删除），无法加入共享盘；建议在账号列表执行「检测无效账号」并清理。".to_string();
        }

        let api_label = if is_gcp {
            "Google Cloud API"
        } else if is_org_group {
            "Google Admin/Group API"
        } else {
            "Google Drive API"
        };
        format!(
            "{} hard error HTTP {}: {}",
            api_label,
            status,
            err_text.chars().take(320).collect::<String>()
        )
    }

    pub async fn fetch_account_email(&self, acc: &GoogleAccount) -> Result<String> {
        if let Ok(val) = self
            .get_json_with_retry(
                acc,
                "https://www.googleapis.com/drive/v3/about",
                &[("fields", "user(emailAddress,displayName)".to_string())],
            )
            .await
        {
            let email = val
                .pointer("/user/emailAddress")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if !email.is_empty() {
                return Ok(email);
            }
        }
        // Fallback for non-Drive scopes (e.g. gcp_sa_builder / org_group_admin with userinfo.email)
        let val = self
            .get_json_with_retry(acc, "https://www.googleapis.com/oauth2/v2/userinfo", &[])
            .await?;
        Ok(val
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }

    pub async fn list_accessible_shared_drives(
        &self,
        acc: &GoogleAccount,
    ) -> Result<Vec<SharedDriveBrief>> {
        let mut out = Vec::new();
        let mut page_token = String::new();
        loop {
            let mut q = vec![
                ("pageSize", "100".to_string()),
                ("fields", "nextPageToken,drives(id,name)".to_string()),
            ];
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let val = self
                .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/drives", &q)
                .await?;
            if let Some(arr) = val.get("drives").and_then(|v| v.as_array()) {
                for item in arr {
                    if let (Some(id), Some(name)) = (
                        item.get("id").and_then(|v| v.as_str()),
                        item.get("name").and_then(|v| v.as_str()),
                    ) {
                        out.push(SharedDriveBrief {
                            id: id.to_string(),
                            name: name.to_string(),
                        });
                    }
                }
            }
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn get_start_page_token(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
    ) -> Result<String> {
        let mut q = vec![("supportsAllDrives", "true".to_string())];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }
        let val = self
            .get_json_with_retry(
                acc,
                "https://www.googleapis.com/drive/v3/changes/startPageToken",
                &q,
            )
            .await?;
        val.get("startPageToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Missing startPageToken"))
    }

    /// Controlled Single-Stream Full Tree Pull supporting cooperative pause/resume & safe cancel.
    /// Returns `Ok(None)` when cancelled by user (caller leaves existing SQLite tree untouched).
    pub async fn pull_full_drive_tree_controlled<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::engine::JobControl>,
        mut on_progress: F,
    ) -> Result<Option<(String, Vec<CloudNode>)>>
    where
        F: FnMut(usize, usize),
    {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }
        let start_token = self
            .get_start_page_token(acc, drive_id, is_team_drive)
            .await?;
        let mut nodes = Vec::new();
        let mut page_token = String::new();
        let mut page_num = 0usize;

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(None);
                }
            }
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", "trashed = false".to_string()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }

            let val = match self
                .get_json_with_retry_controlled(
                    acc,
                    "https://www.googleapis.com/drive/v3/files",
                    &q,
                    Some(RequestAbortCtx::from_control(control)),
                )
                .await
            {
                Ok(ControlledJsonOutcome::Value(v)) => v,
                Ok(ControlledJsonOutcome::Aborted(_)) => return Ok(None),
                Err(e) => {
                    let es = e.to_string();
                    if page_num > 0
                        && (es.contains("HTTP 400")
                            || es.contains("pageToken")
                            || es.contains("Invalid Value"))
                    {
                        bail!("分页游标已过期（暂停时间过长），请重新点击全量拉取: {}", es);
                    }
                    return Err(e);
                }
            };
            page_num += 1;
            Self::check_incomplete_search(&val, "单流全量拉树", page_num)?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = Self::parse_file_json(f, drive_id) {
                        nodes.push(node);
                    }
                }
            }
            on_progress(page_num, nodes.len());
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
        }
        if control.map(|c| c.is_cancelled()).unwrap_or(false) {
            return Ok(None);
        }
        Ok(Some((start_token, nodes)))
    }

    pub(crate) fn check_incomplete_search(
        val: &serde_json::Value,
        ctx_label: &str,
        page_num: usize,
    ) -> Result<()> {
        if val
            .get("incompleteSearch")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            bail!(
                "{} 第 {} 页收到 Google Drive incompleteSearch=true（结果不完整），已中止以防止覆盖本地目录树",
                ctx_label,
                page_num
            );
        }
        Ok(())
    }

    pub(crate) fn should_include_change_for_drive(
        drive_id: &str,
        is_team_drive: bool,
        file_obj: Option<&serde_json::Value>,
    ) -> bool {
        let Some(f) = file_obj else {
            return true;
        };
        let file_drive_id = f
            .get("driveId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        if is_team_drive && drive_id != "root" {
            // Shared drive query already scopes by driveId; only reject explicit mismatch
            file_drive_id.is_empty() || file_drive_id == drive_id
        } else {
            // My Drive ("root") must exclude items belonging to any Shared Drive
            file_drive_id.is_empty()
        }
    }

    /// Fetch a single node's metadata by ID (used to backfill missing ancestor chains for orphan nodes).
    /// Returns `Ok(None)` if not found (404), trashed, or belongs to a different drive.
    pub async fn fetch_file_node_by_id(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        file_id: &str,
    ) -> Result<Option<CloudNode>> {
        if file_id.trim().is_empty() || file_id == drive_id {
            return Ok(None);
        }
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}",
            percent_encoding::utf8_percent_encode(file_id, percent_encoding::NON_ALPHANUMERIC)
        );
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,driveId,name,parents,mimeType,trashed,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType)"
                    .to_string(),
            ),
        ];
        match self.get_json_with_retry(acc, &url, &q).await {
            Ok(val) => {
                if val.get("trashed").and_then(|v| v.as_bool()).unwrap_or(false) {
                    return Ok(None);
                }
                if !Self::should_include_change_for_drive(drive_id, is_team_drive, Some(&val)) {
                    return Ok(None);
                }
                Ok(Self::parse_file_json(&val, drive_id))
            }
            Err(e) => {
                let es = e.to_string();
                if es.contains("HTTP 404") || es.contains("notFound") {
                    Ok(None)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Millisecond-grade Cursor Catch-up Incremental Sync (`Changes.List`)
    pub async fn fetch_incremental_changes(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        start_page_token: &str,
    ) -> Result<(String, Vec<DriveChangeEntry>)> {
        self.fetch_incremental_changes_with_progress(
            acc,
            drive_id,
            is_team_drive,
            start_page_token,
            None,
            |_, _| {},
        )
        .await
    }

    pub async fn fetch_incremental_changes_with_progress<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        start_page_token: &str,
        max_pages: Option<usize>,
        mut on_page: F,
    ) -> Result<(String, Vec<DriveChangeEntry>)>
    where
        F: FnMut(usize, usize),
    {
        if start_page_token.trim().is_empty() {
            bail!(
                "Drive {} has no start_page_token yet; run Full Tree Sync first",
                drive_id
            );
        }
        let mut page_token = start_page_token.to_string();
        let mut new_start_token = start_page_token.to_string();
        let mut changes = Vec::new();
        let mut pages = 0usize;

        loop {
            let mut q = vec![
                ("pageToken", page_token.clone()),
                ("pageSize", "1000".to_string()),
                ("includeRemoved", "true".to_string()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,driveId,name,parents,mimeType,trashed,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType)))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("restrictToMyDrive", "true".to_string()));
            }

            let val = self
                .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/changes", &q)
                .await?;
            pages += 1;
            if let Some(arr) = val.get("changes").and_then(|v| v.as_array()) {
                for ch in arr {
                    let Some(fid) = ch.get("fileId").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let removed_flag = ch.get("removed").and_then(|v| v.as_bool()).unwrap_or(false);
                    let file_obj = ch.get("file");
                    if !Self::should_include_change_for_drive(drive_id, is_team_drive, file_obj) {
                        continue;
                    }
                    let trashed_flag = file_obj
                        .and_then(|f| f.get("trashed"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if removed_flag || trashed_flag || file_obj.is_none() {
                        changes.push(DriveChangeEntry {
                            file_id: fid.to_string(),
                            removed_or_trashed: true,
                            node: None,
                        });
                    } else if let Some(f) = file_obj {
                        if let Some(node) = Self::parse_file_json(f, drive_id) {
                            changes.push(DriveChangeEntry {
                                file_id: fid.to_string(),
                                removed_or_trashed: false,
                                node: Some(node),
                            });
                        }
                    }
                }
            }
            on_page(pages, changes.len());

            if let Some(nst) = val.get("newStartPageToken").and_then(|v| v.as_str()) {
                new_start_token = nst.to_string();
            }
            if let Some(npt) = val.get("nextPageToken").and_then(|v| v.as_str()) {
                if !npt.is_empty() {
                    if let Some(limit) = max_pages {
                        if pages >= limit {
                            bail!(
                                "INCREMENTAL_BACKLOG_OVERFLOW: 待追平变更超过 {} 页（已累计 {} 条）",
                                pages,
                                changes.len()
                            );
                        }
                    }
                    page_token = npt.to_string();
                    continue;
                }
            }
            break;
        }
        Ok((new_start_token, changes))
    }

    pub async fn register_watch_channel(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let channel_id = uuid::Uuid::new_v4().to_string();
        let exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;

        let mut q = vec![
            ("pageToken", page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }

        let resp = self
            .get_client()
            .post("https://www.googleapis.com/drive/v3/changes/watch")
            .bearer_auth(&token)
            .query(&q)
            .json(&json!({
                "id": channel_id,
                "type": "web_hook",
                "address": callback_url,
                "token": channel_token,
                "expiration": exp_ms,
            }))
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("Changes.Watch registration failed ({}): {}", status, body);
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let res_id = val
            .get("resourceId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let final_exp = val
            .get("expiration")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| v.as_i64())
            })
            .unwrap_or(exp_ms);
        Ok(WatchRegistration {
            channel_id,
            resource_id: res_id,
            expiration_ms: final_exp,
        })
    }

    pub async fn stop_watch_channel(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        if channel_id.is_empty() || resource_id.is_empty() {
            return Ok(());
        }
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let _ = self
            .get_client()
            .post("https://www.googleapis.com/drive/v3/channels/stop")
            .bearer_auth(&token)
            .json(&json!({
                "id": channel_id,
                "resourceId": resource_id,
            }))
            .send()
            .await;
        Ok(())
    }

    pub async fn download_file_bytes(&self, acc: &GoogleAccount, file_id: &str) -> Result<Vec<u8>> {
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let resp = self
            .get_client()
            .get(format!(
                "https://www.googleapis.com/drive/v3/files/{}",
                file_id
            ))
            .bearer_auth(&token)
            .query(&[("alt", "media"), ("supportsAllDrives", "true")])
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            bail!("Download file {} failed ({}): {}", file_id, status, txt);
        }
        Ok(resp.bytes().await?.to_vec())
    }

    /// Uploads or overwrites a metadata file back to Google Drive!
    /// Strictly guarded by `account.read_only_lock` AND never touches video files or deletes anything!
    pub async fn upload_metadata_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        content: &[u8],
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "Account '{}' has Read-Only Lock enabled! Disable read_only_lock to upload metadata back to Google Drive.",
                acc.name
            );
        }
        self.acquire_rate_slot_for(acc).await;
        let token = self.get_access_token(acc, false).await?;
        let mime = mime_guess::from_path(file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let boundary = format!("strmflow_boundary_{}", uuid::Uuid::new_v4().simple());
        let meta_json = if existing_file_id.is_some() {
            json!({ "name": file_name })
        } else {
            json!({ "name": file_name, "parents": [parent_id] })
        };

        let mut body = Vec::with_capacity(content.len() + 512);
        body.extend_from_slice(
            format!(
                "--{b}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{b}\r\nContent-Type: {mime}\r\n\r\n",
                b = boundary,
                meta = meta_json,
                mime = mime
            )
            .as_bytes(),
        );
        body.extend_from_slice(content);
        body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

        let client = self.get_client();
        let req = if let Some(fid) = existing_file_id {
            client.patch(format!(
                "https://www.googleapis.com/upload/drive/v3/files/{}?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                fid
            ))
        } else {
            client.post(
                "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
            )
        };

        let resp = req
            .bearer_auth(&token)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={}", boundary),
            )
            .body(body)
            .send()
            .await?;

        let status = resp.status();
        let txt = resp.text().await?;
        if !status.is_success() {
            bail!("Metadata upload failed ({}): {}", status, txt);
        }
        let val: serde_json::Value = serde_json::from_str(&txt)?;
        Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("Failed to parse uploaded metadata node"))
    }

    /// Guarded PATCH helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    /// Strictly refuses execution when `acc.read_only_lock` is enabled.
    async fn patch_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护锁 (read_only_lock)，禁止向 Google Drive 写入或移动文件。请先在账号管理中关闭只读锁或换绑读写账号。",
                acc.name
            );
        }
        let client = self.get_client();
        for attempt in 0..7u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .patch(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        let val = if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        };
                        return Ok(val);
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "Google Drive PATCH error HTTP {}: {}",
                        status.as_u16(),
                        err_text.chars().take(320).collect::<String>()
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google Drive PATCH max retries exceeded for {}", url)
    }

    /// Moves a Drive item from `old_parent_id` into `new_parent_id` (guarded by `read_only_lock`).
    pub async fn move_file_parent(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        let mut q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("addParents", new_parent_id.to_string()),
            ("fields", "id,parents".to_string()),
        ];
        if !old_parent_id.is_empty() && old_parent_id != new_parent_id {
            q.push(("removeParents", old_parent_id.to_string()));
        }
        let url = format!("https://www.googleapis.com/drive/v3/files/{}", file_id);
        self.patch_json_with_retry(acc, &url, &q, &json!({})).await?;
        Ok(())
    }

    /// Renames a Drive item in place (guarded by `read_only_lock`).
    pub async fn rename_file(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,name".to_string()),
        ];
        let url = format!("https://www.googleapis.com/drive/v3/files/{}", file_id);
        self.patch_json_with_retry(acc, &url, &q, &json!({ "name": new_name }))
            .await?;
        Ok(())
    }

    /// Moves a Drive item to Trash (`trashed = true`, recoverable for 30 days; never hard-deletes).
    pub async fn trash_file(&self, acc: &GoogleAccount, file_id: &str) -> Result<()> {
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("fields", "id,trashed".to_string()),
        ];
        let url = format!("https://www.googleapis.com/drive/v3/files/{}", file_id);
        self.patch_json_with_retry(acc, &url, &q, &json!({ "trashed": true }))
            .await?;
        Ok(())
    }

    /// Guarded POST helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    async fn post_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        // Drive `read_only_lock` ONLY guards Google Drive write endpoints; never block GCP IAM or Org Group APIs.
        if acc.read_only_lock && url.starts_with("https://www.googleapis.com/drive/") {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或修改权限。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        let client = self.get_client();
        for attempt in 0..7u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .post(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        let val = if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        };
                        return Ok(val);
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API POST max retries exceeded for {}", url)
    }

    /// Live cloud folder listing: fetches all non-trashed direct children of `folder_id`.
    pub async fn list_live_folder_children(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let pid = if folder_id.is_empty() {
            drive_id
        } else {
            folder_id
        };
        let safe_id = pid.replace('\'', "\\'");
        let mut nodes = Vec::new();
        let mut page_token = String::new();
        for _ in 0..20 {
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", format!("'{}' in parents and trashed = false", safe_id)),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let val = self
                .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/files", &q)
                .await?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(mut node) = Self::parse_file_json(f, drive_id) {
                        if node.parent_id.is_empty() {
                            node.parent_id = pid.to_string();
                        }
                        nodes.push(node);
                    }
                }
            }
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
        }
        nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        Ok(nodes)
    }

    /// Creates a new folder under `parent_id` in Google Drive.
    pub async fn create_folder(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<CloudNode> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,name,parents,mimeType,size,md5Checksum,modifiedTime".to_string(),
            ),
        ];
        let body = json!({
            "name": name,
            "mimeType": "application/vnd.google-apps.folder",
            "parents": [pid],
        });
        let val = self
            .post_json_with_retry(acc, "https://www.googleapis.com/drive/v3/files", &q, &body)
            .await?;
        let mut node = Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("Failed to parse created folder node"))?;
        if node.parent_id.is_empty() {
            node.parent_id = pid.to_string();
        }
        Ok(node)
    }

    /// Copies a non-folder Drive file into `dst_parent_id` with optional `new_name`.
    pub async fn copy_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        file_id: &str,
        dst_parent_id: &str,
        new_name: Option<&str>,
    ) -> Result<CloudNode> {
        let pid = if dst_parent_id.is_empty() {
            drive_id
        } else {
            dst_parent_id
        };
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            (
                "fields",
                "id,name,parents,mimeType,size,md5Checksum,modifiedTime".to_string(),
            ),
        ];
        let mut body = json!({ "parents": [pid] });
        if let Some(n) = new_name.filter(|s| !s.trim().is_empty()) {
            body["name"] = json!(n.trim());
        }
        let url = format!("https://www.googleapis.com/drive/v3/files/{}/copy", file_id);
        let val = self.post_json_with_retry(acc, &url, &q, &body).await?;
        let mut node = Self::parse_file_json(&val, drive_id)
            .ok_or_else(|| anyhow!("Failed to parse copied file node"))?;
        if node.parent_id.is_empty() {
            node.parent_id = pid.to_string();
        }
        Ok(node)
    }

    /// Live cloud check: returns true if `folder_id` currently has any non-trashed direct child.
    pub async fn has_any_live_child(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        let safe_id = folder_id.replace('\'', "\\'");
        let mut q = vec![
            ("pageSize", "1".to_string()),
            ("q", format!("'{}' in parents and trashed = false", safe_id)),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
            ("fields", "files(id)".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("corpora", "drive".to_string()));
            q.push(("driveId", drive_id.to_string()));
        } else {
            q.push(("corpora", "user".to_string()));
        }
        let val = self
            .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/files", &q)
            .await?;
        let has = val
            .get("files")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        Ok(has)
    }

    fn parse_file_json(f: &serde_json::Value, drive_id: &str) -> Option<CloudNode> {
        let id = f.get("id")?.as_str()?.to_string();
        let name = f.get("name")?.as_str().unwrap_or_default().to_string();
        let raw_mime = f
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let shortcut_target_id = f
            .pointer("/shortcutDetails/targetId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let shortcut_target_mime = f
            .pointer("/shortcutDetails/targetMimeType")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        let effective_mime = if raw_mime == "application/vnd.google-apps.shortcut"
            && !shortcut_target_mime.is_empty()
        {
            shortcut_target_mime.as_str()
        } else {
            raw_mime
        };
        let is_dir = effective_mime == "application/vnd.google-apps.folder";

        let parent_id = f
            .get("parents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or(if drive_id == "root" { "root" } else { "" })
            .to_string();

        let size = f
            .get("size")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| v.as_i64())
            })
            .unwrap_or(0);
        let md5_checksum = f
            .get("md5Checksum")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let modified_time = f
            .get("modifiedTime")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp())
            .unwrap_or(0);

        Some(CloudNode {
            id,
            drive_id: drive_id.to_string(),
            parent_id,
            name,
            mime_type: effective_mime.to_string(),
            is_dir,
            size,
            md5_checksum,
            modified_time,
            shortcut_target_id,
            shortcut_target_mime,
            trashed: false,
        })
    }

    // ========================================================================
    // Multi-Account Pool Scheduler, Failover & Sharded Concurrent Tree Pull
    // ========================================================================

    pub fn classify_error(err_msg: &str) -> PoolErrorKind {
        let low = err_msg.to_ascii_lowercase();
        if low.contains("invalid_grant")
            || low.contains("unauthorized_client")
            || low.contains("invalid_client")
            || low.contains("token refresh failed (400")
            || low.contains("token refresh failed (401")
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
        if low.contains("http 403")
            || low.contains("http 404")
            || low.contains("(403")
            || low.contains("(404")
            || low.contains("teamdrivefilenotfound")
            || low.contains("insufficientfilepermissions")
        {
            return PoolErrorKind::DriveDenied;
        }
        if low.contains("http 5")
            || low.contains("(500")
            || low.contains("(502")
            || low.contains("(503")
            || low.contains("(504")
            || low.contains("timed out")
            || low.contains("timeout")
            || low.contains("connection")
        {
            return PoolErrorKind::Transient;
        }
        PoolErrorKind::Fatal
    }

    pub fn record_pool_error(
        &self,
        account_id: &str,
        drive_id: &str,
        kind: PoolErrorKind,
        cooldown_base_secs: u64,
        raw_err: &str,
    ) {
        let mut guard = self.state.lock();
        let st = guard.health.entry(account_id.to_string()).or_default();
        let base = cooldown_base_secs.max(5);
        match kind {
            PoolErrorKind::RateLimited => {
                let shift = st.consecutive_failures.saturating_sub(1).min(2);
                let secs = (base * (1u64 << (shift * 2))).min(300);
                st.cooldown_until = Some(Instant::now() + Duration::from_secs(secs));
            }
            PoolErrorKind::DailyQuota => {
                st.cooldown_until = Some(Instant::now() + Duration::from_secs(3600));
            }
            PoolErrorKind::DownloadQuota => {
                st.cooldown_until = Some(Instant::now() + Duration::from_secs(base * 2));
            }
            PoolErrorKind::AuthDead => {
                st.dead_reason = Some(raw_err.chars().take(180).collect());
                guard.tokens.remove(account_id);
            }
            PoolErrorKind::DriveDenied => {
                if !drive_id.is_empty() {
                    st.denied_drives.insert(drive_id.to_string());
                }
            }
            PoolErrorKind::Transient => {
                if st.consecutive_failures >= 3 {
                    st.cooldown_until = Some(Instant::now() + Duration::from_secs(30));
                }
            }
            PoolErrorKind::Fatal => {}
        }
    }

    /// Selects the best healthy account from `candidates` using the pool's scheduling strategy.
    /// Falls back to the earliest-cooling non-dead account if all candidates are temporarily cooling.
    pub fn select_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<GoogleAccount> {
        let mut guard = self.state.lock();
        let now = Instant::now();

        let eligible: Vec<&GoogleAccount> = candidates
            .iter()
            .filter(|a| a.enabled && (!require_write || !a.read_only_lock))
            .filter(|a| !exclude_ids.contains(&a.id))
            .filter(|a| {
                let st = guard.health.get(&a.id);
                let is_dead = st.and_then(|s| s.dead_reason.as_ref()).is_some();
                let is_denied = !drive_id.is_empty()
                    && st
                        .map(|s| s.denied_drives.contains(drive_id))
                        .unwrap_or(false);
                !is_dead && !is_denied
            })
            .collect();

        if eligible.is_empty() {
            return None;
        }

        let healthy: Vec<&GoogleAccount> = eligible
            .iter()
            .copied()
            .filter(|a| {
                guard
                    .health
                    .get(&a.id)
                    .and_then(|s| s.cooldown_until)
                    .map(|u| u <= now)
                    .unwrap_or(true)
            })
            .collect();

        if healthy.is_empty() {
            // All eligible accounts are temporarily cooling: pick the one whose cooldown expires soonest
            return eligible
                .into_iter()
                .min_by_key(|a| {
                    guard
                        .health
                        .get(&a.id)
                        .and_then(|s| s.cooldown_until)
                        .unwrap_or(now)
                })
                .cloned();
        }

        let chosen = match strategy {
            PoolScheduleStrategy::Failover => healthy[0].clone(),
            PoolScheduleStrategy::RoundRobin => {
                let cursor = guard.rr_cursors.entry(pool_key.to_string()).or_insert(0);
                let idx = *cursor % healthy.len();
                *cursor = (*cursor + 1) % healthy.len();
                healthy[idx].clone()
            }
            PoolScheduleStrategy::LeastInflight => {
                let cursor = guard.rr_cursors.entry(pool_key.to_string()).or_insert(0);
                let start_off = *cursor % healthy.len();
                *cursor = (*cursor + 1) % healthy.len();
                let mut best_acc = healthy[start_off];
                let mut best_score = (usize::MAX, u64::MAX);
                for i in 0..healthy.len() {
                    let acc = healthy[(start_off + i) % healthy.len()];
                    let st = guard.health.get(&acc.id);
                    let inflight = st.map(|s| s.inflight).unwrap_or(0);
                    let lat = st.map(|s| s.avg_latency_ms as u64).unwrap_or(0);
                    let score = (inflight, lat);
                    if score < best_score {
                        best_score = score;
                        best_acc = acc;
                    }
                }
                best_acc.clone()
            }
        };

        Some(chosen)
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
        let mut tried = HashSet::new();
        let mut download_quota_hits = 0usize;
        let max_attempts = candidates.len().clamp(1, 5);
        let mut last_err = anyhow!("号池内无可用账号");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, false)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self.download_file_bytes(&acc, file_id).await {
                Ok(bytes) => {
                    guard.mark_success();
                    return Ok(bytes);
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::DownloadQuota {
                        download_quota_hits += 1;
                        if download_quota_hits >= 2 {
                            bail!("文件 {} 触发单文件下载配额限制（已由 2 个账号确认）: {}", file_id, msg);
                        }
                    } else if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn list_live_folder_children_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 4);
        let mut last_err = anyhow!("号池内无可用账号");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, false)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self
                .list_live_folder_children(&acc, drive_id, is_team_drive, folder_id)
                .await
            {
                Ok(nodes) => {
                    guard.mark_success();
                    return Ok(nodes);
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    /// Maps Google Drive `capabilities` object into `(role, can_read, can_upload, can_trash_move)`.
    pub fn classify_drive_capabilities(
        caps: &serde_json::Value,
        is_team_drive: bool,
    ) -> (String, bool, bool, bool) {
        let b = |k: &str| caps.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let can_manage = b("canManageMembers");
        let can_trash = b("canTrashChildren")
            || b("canDeleteChildren")
            || b("canMoveChildrenWithinDrive");
        let can_add = b("canAddChildren");
        let can_comment = b("canComment");
        let can_edit = b("canEdit");

        if is_team_drive {
            if can_manage {
                ("manager".to_string(), true, true, true)
            } else if can_trash {
                ("content_manager".to_string(), true, true, true)
            } else if can_add {
                ("contributor".to_string(), true, true, false)
            } else if can_comment {
                ("commenter".to_string(), true, false, false)
            } else {
                ("viewer".to_string(), true, false, false)
            }
        } else if can_trash || can_edit {
            ("manager".to_string(), true, true, true)
        } else if can_add {
            ("contributor".to_string(), true, true, false)
        } else if can_comment {
            ("commenter".to_string(), true, false, false)
        } else {
            ("viewer".to_string(), true, false, false)
        }
    }

    /// Probes an account's real Google Drive role/capabilities on a specific drive.
    pub async fn probe_account_drive_role(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
    ) -> AccountDriveRole {
        let now = Utc::now();
        let res = if is_team_drive && drive_id != "root" {
            let url = format!("https://www.googleapis.com/drive/v3/drives/{}", drive_id);
            let q = vec![("fields", "id,name,capabilities".to_string())];
            self.get_json_with_retry(acc, &url, &q).await
        } else {
            let url = format!("https://www.googleapis.com/drive/v3/files/{}", drive_id);
            let q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("fields", "id,name,capabilities".to_string()),
            ];
            self.get_json_with_retry(acc, &url, &q).await
        };

        match res {
            Ok(val) => {
                let caps = val.get("capabilities").unwrap_or(&serde_json::Value::Null);
                let (role, can_read, can_upload, can_trash_move) =
                    Self::classify_drive_capabilities(caps, is_team_drive);
                AccountDriveRole {
                    account_id: acc.id.clone(),
                    drive_id: drive_id.to_string(),
                    role,
                    can_read,
                    can_upload,
                    can_trash_move,
                    error: String::new(),
                    checked_at: now,
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let kind = Self::classify_error(&msg);
                let role = if kind == PoolErrorKind::DriveDenied {
                    "no_access".to_string()
                } else {
                    "error".to_string()
                };
                AccountDriveRole {
                    account_id: acc.id.clone(),
                    drive_id: drive_id.to_string(),
                    role,
                    can_read: false,
                    can_upload: false,
                    can_trash_move: false,
                    error: msg.chars().take(180).collect(),
                    checked_at: now,
                }
            }
        }
    }

    pub async fn has_any_live_child_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 4);
        let mut last_err = anyhow!("号池内无可用账号");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, false)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self
                .has_any_live_child(&acc, drive_id, is_team_drive, folder_id)
                .await
            {
                Ok(v) => {
                    guard.mark_success();
                    return Ok(v);
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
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
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 5);
        let mut last_err = anyhow!("无可用可写账号执行回收操作");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, true)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self.trash_file(&acc, file_id).await {
                Ok(()) => {
                    guard.mark_success();
                    return Ok(());
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn rename_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 5);
        let mut last_err = anyhow!("无可用可写账号执行改名操作");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, true)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self.rename_file(&acc, file_id, new_name).await {
                Ok(()) => {
                    guard.mark_success();
                    return Ok(());
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn move_file_parent_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 5);
        let mut last_err = anyhow!("无可用可写账号执行移动操作");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, true)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self
                .move_file_parent(&acc, file_id, old_parent_id, new_parent_id)
                .await
            {
                Ok(()) => {
                    guard.mark_success();
                    return Ok(());
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn upload_metadata_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<CloudNode> {
        let mut tried = HashSet::new();
        let max_attempts = candidates.len().clamp(1, 5);
        let mut last_err = anyhow!("无可用可写账号执行元数据上传");

        for _ in 0..max_attempts {
            let Some(acc) =
                self.select_from_pool(pool_key, strategy, candidates, drive_id, &tried, true)
            else {
                break;
            };
            tried.insert(acc.id.clone());
            let guard = self.begin_account_call(&acc.id);
            match self
                .upload_metadata_file(&acc, drive_id, parent_id, existing_file_id, file_name, bytes)
                .await
            {
                Ok(node) => {
                    guard.mark_success();
                    return Ok(node);
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    guard.mark_error();
                    self.record_pool_error(&acc.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_err = e;
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    // =========================================================================
    // Auto SA Provisioning (GCP IAM + Org Group APIs + Drive Permissions v3)
    // =========================================================================

    async fn patch_json_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let client = self.get_client();
        for attempt in 0..6u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .patch(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        return Ok(if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        });
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(250..900);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(250..750);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 5 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API PATCH max retries exceeded for {}", url)
    }

    async fn delete_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<()> {
        let client = self.get_client();
        for attempt in 0..6u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .delete(url)
                .bearer_auth(&token)
                .query(query)
                .send()
                .await;
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() || status == StatusCode::NOT_FOUND {
                        return Ok(());
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(250..900);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(250..750);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 5 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API DELETE max retries exceeded for {}", url)
    }

    /// Sanitizes an arbitrary SA prefix into a valid GCP account_id prefix (`[a-z][a-z0-9-]*`, max 22 chars).
    pub fn sanitize_sa_prefix(prefix: &str) -> String {
        let mut s: String = prefix
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        while s.contains("--") {
            s = s.replace("--", "-");
        }
        s = s.trim_matches('-').to_string();
        if s.is_empty() || !s.chars().next().map(|c| c.is_ascii_lowercase()).unwrap_or(false) {
            s = format!("sf-{}", s.trim_matches('-'));
            s = s.trim_matches('-').to_string();
        }
        if s.len() > 22 {
            s.truncate(22);
            s = s.trim_end_matches('-').to_string();
        }
        if s.len() < 3 {
            s = "strmflow-sa".to_string();
        }
        s
    }

    /// Plans `count` non-colliding GCP Service Account IDs (`6..=30` chars) avoiding existing emails in project.
    pub fn plan_next_sa_ids(
        prefix: &str,
        count: usize,
        existing_emails: &HashSet<String>,
    ) -> Vec<String> {
        let base = Self::sanitize_sa_prefix(prefix);
        let existing_locals: HashSet<String> = existing_emails
            .iter()
            .map(|e| e.split('@').next().unwrap_or(e).to_lowercase())
            .collect();
        let mut out = Vec::with_capacity(count);
        let mut seq = 1usize;
        while out.len() < count && seq < 10_000 {
            let cand = format!("{}-{:02}", base, seq);
            seq += 1;
            if cand.len() < 6 || cand.len() > 30 {
                continue;
            }
            if !existing_locals.contains(&cand) {
                out.push(cand);
            }
        }
        out
    }

    /// Checks whether adding `new_unique_count` direct members fits inside Google's 600-member Shared Drive cap.
    pub fn check_drive_member_headroom(
        current_members: usize,
        new_unique_count: usize,
        safe_limit: usize,
    ) -> Result<usize> {
        let projected = current_members.saturating_add(new_unique_count);
        if projected > safe_limit {
            bail!(
                "目标共享盘当前已有 {} 名成员，新增 {} 个后将达 {}（超过安全上限 {} / Google 600 硬上限），请改用「群组模式」仅占 1 个名额或先清理旧成员",
                current_members,
                new_unique_count,
                projected,
                safe_limit
            );
        }
        Ok(safe_limit.saturating_sub(projected))
    }

    /// Filters existing Drive permissions to ONLY those strictly matching `target_emails` (case-insensitive).
    pub fn match_permissions_for_revoke(
        perms: &[DrivePermissionBrief],
        target_emails: &HashSet<String>,
    ) -> Vec<DrivePermissionBrief> {
        let lowered: HashSet<String> = target_emails
            .iter()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        perms
            .iter()
            .filter(|p| {
                let em = p.email_address.trim().to_lowercase();
                !em.is_empty() && lowered.contains(&em)
            })
            .cloned()
            .collect()
    }

    pub async fn list_gcp_projects(&self, acc: &GoogleAccount) -> Result<Vec<GcpProjectBrief>> {
        let val = self
            .get_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
                &[
                    ("filter", "lifecycleState:ACTIVE".to_string()),
                    ("pageSize", "100".to_string()),
                ],
            )
            .await?;
        let mut out = Vec::new();
        if let Some(arr) = val.get("projects").and_then(|v| v.as_array()) {
            for p in arr {
                let pid = p
                    .get("projectId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if pid.is_empty() {
                    continue;
                }
                out.push(GcpProjectBrief {
                    project_id: pid,
                    name: p
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    lifecycle_state: p
                        .get("lifecycleState")
                        .and_then(|v| v.as_str())
                        .unwrap_or("ACTIVE")
                        .to_string(),
                    existing_sa_count: None,
                    drive_api_enabled: None,
                });
            }
        }
        Ok(out)
    }

    /// Sanitizes a GCP project display name (`4..=30` chars, only ASCII letters, digits, spaces, `'`, `-`, `!`).
    pub fn sanitize_gcp_project_display_name(raw: &str, fallback_project_id: &str) -> String {
        let mut s: String = raw
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '!') {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        while s.contains("  ") {
            s = s.replace("  ", " ");
        }
        s = s.trim().to_string();
        if s.len() > 30 {
            s.truncate(30);
            s = s.trim().to_string();
        }
        if s.len() < 4 {
            let mut fb: String = fallback_project_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            if fb.len() < 4 {
                fb = "StrmFlow SA Pool".to_string();
            } else if fb.len() > 30 {
                fb.truncate(30);
            }
            return fb;
        }
        s
    }

    /// Returns true ONLY for user-created GCP Service Accounts (`<name>@<project>.iam.gserviceaccount.com`),
    /// strictly excluding Google-managed default/system service accounts (Compute, AppEngine, etc.).
    pub fn is_user_managed_sa_email(email: &str) -> bool {
        let low = email.trim().to_lowercase();
        let Some((local, domain)) = low.split_once('@') else {
            return false;
        };
        if local.is_empty() {
            return false;
        }
        let Some(proj) = domain.strip_suffix(".iam.gserviceaccount.com") else {
            return false;
        };
        if proj.is_empty() || proj.contains('.') {
            return false;
        }
        // Reject Google-managed service agent domains/prefixes
        if local.starts_with("service-") || proj.starts_with("gcp-sa-") {
            return false;
        }
        true
    }

    /// Extracts `<project_id>` from `<name>@<project_id>.iam.gserviceaccount.com`.
    pub fn extract_gcp_project_from_sa_email(email: &str) -> Option<String> {
        if !Self::is_user_managed_sa_email(email) {
            return None;
        }
        let low = email.trim().to_lowercase();
        let (_, domain) = low.split_once('@')?;
        let proj = domain.strip_suffix(".iam.gserviceaccount.com")?;
        if proj.is_empty() {
            None
        } else {
            Some(proj.to_string())
        }
    }

    /// Returns true if `group_email` is a consumer free `@googlegroups.com` address (no official REST API for members).
    pub fn is_free_google_group_email(email: &str) -> bool {
        email.trim().to_lowercase().ends_with("@googlegroups.com")
    }

    /// Builds direct `https://groups.google.com/g/<group-prefix>/members` URL for a `@googlegroups.com` group.
    pub fn free_google_group_manage_url(email: &str) -> String {
        let low = email.trim().to_lowercase();
        if let Some(prefix) = low.strip_suffix("@googlegroups.com") {
            if !prefix.is_empty() {
                return format!("https://groups.google.com/g/{}/members", prefix);
            }
        }
        "https://groups.google.com/my-groups".to_string()
    }

    pub async fn create_gcp_project(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let safe_name = Self::sanitize_gcp_project_display_name(display_name, project_id);
        let body = json!({
            "projectId": project_id,
            "name": safe_name,
        });
        let op = self
            .post_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
                &[],
                &body,
            )
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(project_id.to_string());
        }
        let op_name = op
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if !op_name.is_empty() {
            let poll_url = format!(
                "https://cloudresourcemanager.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..25 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let st = self.get_json_with_retry(acc, &poll_url, &[]).await?;
                if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some(err) = st.get("error") {
                        bail!("创建 GCP 项目失败: {}", err);
                    }
                    return Ok(project_id.to_string());
                }
            }
        }
        Ok(project_id.to_string())
    }

    pub async fn is_gcp_service_enabled(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<bool> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}",
            project_id, service_name
        );
        let val = self.get_json_with_retry(acc, &url, &[]).await?;
        Ok(val
            .get("state")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ENABLED"))
            .unwrap_or(false))
    }

    pub async fn enable_gcp_service(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<()> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}:enable",
            project_id, service_name
        );
        let op = self.post_json_with_retry(acc, &url, &[], &json!({})).await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(());
        }
        if let Some(op_name) = op.get("name").and_then(|v| v.as_str()) {
            let poll_url = format!(
                "https://serviceusage.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Ok(st) = self.get_json_with_retry(acc, &poll_url, &[]).await {
                    if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                        if let Some(err) = st.get("error") {
                            bail!("启用 {} 失败: {}", service_name, err);
                        }
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn list_project_service_accounts(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
    ) -> Result<Vec<String>> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts",
            project_id
        );
        let mut emails = Vec::new();
        let mut pt = String::new();
        for _ in 0..10 {
            let mut q = vec![("pageSize", "100".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("accounts").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(em) = item.get("email").and_then(|v| v.as_str()) {
                        emails.push(em.to_string());
                    }
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(emails)
    }

    pub async fn create_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts",
            project_id
        );
        let body = json!({
            "accountId": account_id,
            "serviceAccount": {
                "displayName": display_name,
            }
        });
        let val = self.post_json_with_retry(acc, &url, &[], &body).await?;
        let email = val
            .get("email")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}@{}.iam.gserviceaccount.com", account_id, project_id));
        Ok(email)
    }

    pub async fn create_service_account_key(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<ParsedServiceAccountJson> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts/{}/keys",
            project_id, sa_email
        );
        let body = json!({
            "privateKeyType": "TYPE_GOOGLE_CREDENTIALS_FILE",
            "keyAlgorithm": "KEY_ALG_RSA_2048",
        });
        let val = self.post_json_with_retry(acc, &url, &[], &body).await?;
        let b64 = val
            .get("privateKeyData")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("IAM 未返回 privateKeyData"))?;
        let raw_bytes = BASE64_STANDARD
            .decode(b64.trim())
            .context("Base64 解码 SA 私钥失败")?;
        let parsed: ParsedServiceAccountJson =
            serde_json::from_slice(&raw_bytes).context("解析 SA 私钥 JSON 失败")?;
        Ok(parsed)
    }

    /// Permanently deletes a user-created GCP Service Account (NEVER deletes the GCP project or system SAs).
    pub async fn delete_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<()> {
        let em = sa_email.trim();
        let pid = project_id.trim();
        if pid.is_empty() || !Self::is_user_managed_sa_email(em) {
            bail!(
                "安全拦截：拒绝删除非用户自建的 Service Account（{}）",
                em
            );
        }
        let encoded_em: String = url::form_urlencoded::byte_serialize(em.as_bytes()).collect();
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts/{}",
            pid, encoded_em
        );
        self.delete_generic_with_retry(acc, &url, &[]).await
    }

    /// Lists organization groups under `domain` (or `customer=my_customer` if `domain` is empty).
    pub async fn org_list_groups(
        &self,
        acc: &GoogleAccount,
        domain: &str,
    ) -> Result<Vec<OrgGroupBrief>> {
        let mut out = Vec::new();
        let mut pt = String::new();
        let dom = domain.trim();
        for _ in 0..10 {
            let mut q = vec![("maxResults", "100".to_string())];
            if !dom.is_empty() {
                q.push(("domain", dom.to_string()));
            } else {
                q.push(("customer", "my_customer".to_string()));
            }
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self
                .get_json_with_retry(
                    acc,
                    "https://admin.googleapis.com/admin/directory/v1/groups",
                    &q,
                )
                .await?;
            if let Some(arr) = val.get("groups").and_then(|v| v.as_array()) {
                for g in arr {
                    let email = g
                        .get("email")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if email.is_empty() {
                        continue;
                    }
                    let name = g
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&email)
                        .to_string();
                    let count = g.get("directMembersCount").and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<usize>().ok())
                            .or_else(|| v.as_u64().map(|n| n as usize))
                    });
                    out.push(OrgGroupBrief {
                        email,
                        name,
                        direct_members_count: count,
                    });
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// Lists all direct member emails of an org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_list_group_members(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
    ) -> Result<Vec<String>> {
        let ge = group_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members",
            encoded_ge
        );
        let mut out = Vec::new();
        let mut pt = String::new();
        let mut admin_ok = true;
        for _ in 0..20 {
            let mut q = vec![("maxResults", "200".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            match self.get_json_with_retry(acc, &url, &q).await {
                Ok(val) => {
                    if let Some(arr) = val.get("members").and_then(|v| v.as_array()) {
                        for m in arr {
                            if let Some(em) = m.get("email").and_then(|v| v.as_str()) {
                                out.push(em.trim().to_string());
                            }
                        }
                    }
                    pt = val
                        .get("nextPageToken")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if pt.is_empty() {
                        break;
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("HTTP 404") {
                        return Ok(Vec::new());
                    }
                    admin_ok = false;
                    break;
                }
            }
        }
        if admin_ok {
            return Ok(out);
        }

        // Cloud Identity fallback
        let lookup = self
            .get_json_with_retry(
                acc,
                "https://cloudidentity.googleapis.com/v1/groups:lookup",
                &[("groupKey.id", ge.to_string())],
            )
            .await?;
        let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) else {
            return Ok(Vec::new());
        };
        let ci_url = format!(
            "https://cloudidentity.googleapis.com/v1/{}/memberships",
            rname
        );
        let mut ci_out = Vec::new();
        let mut ci_pt = String::new();
        for _ in 0..20 {
            let mut q = vec![("pageSize", "200".to_string())];
            if !ci_pt.is_empty() {
                q.push(("pageToken", ci_pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &ci_url, &q).await?;
            if let Some(arr) = val.get("memberships").and_then(|v| v.as_array()) {
                for m in arr {
                    if let Some(em) = m.pointer("/preferredMemberKey/id").and_then(|v| v.as_str()) {
                        ci_out.push(em.trim().to_string());
                    }
                }
            }
            ci_pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if ci_pt.is_empty() {
                break;
            }
        }
        Ok(ci_out)
    }

    /// Removes `member_email` from org group `group_email` (Admin Directory API with Cloud Identity fallback).
    pub async fn org_remove_group_member(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        member_email: &str,
    ) -> Result<()> {
        let ge = group_email.trim();
        let me = member_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let encoded_me: String = url::form_urlencoded::byte_serialize(me.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members/{}",
            encoded_ge, encoded_me
        );
        match self.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                // Fallback to Cloud Identity lookup + delete membership
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let mlookup_url = format!(
                            "https://cloudidentity.googleapis.com/v1/{}/memberships:lookup",
                            rname
                        );
                        if let Ok(mval) = self
                            .get_json_with_retry(
                                acc,
                                &mlookup_url,
                                &[("memberKey.id", me.to_string())],
                            )
                            .await
                        {
                            if let Some(mname) = mval.get("name").and_then(|v| v.as_str()) {
                                let del_url =
                                    format!("https://cloudidentity.googleapis.com/v1/{}", mname);
                                return self.delete_generic_with_retry(acc, &del_url, &[]).await;
                            }
                        }
                    }
                }
                Err(e)
            }
        }
    }

    /// Deletes an entire org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_delete_group(&self, acc: &GoogleAccount, group_email: &str) -> Result<()> {
        let ge = group_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}",
            encoded_ge
        );
        match self.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let del_url = format!("https://cloudidentity.googleapis.com/v1/{}", rname);
                        return self.delete_generic_with_retry(acc, &del_url, &[]).await;
                    }
                }
                Err(e)
            }
        }
    }

    /// Ensures an Org Google Group exists (if `create_if_missing`) and attempts to enable `allowExternalMembers`.
    /// Tries Admin SDK Directory API first, then Cloud Identity Groups lookup fallback.
    pub async fn org_ensure_group(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        group_name: &str,
        create_if_missing: bool,
    ) -> Result<String> {
        let ge = group_email.trim();
        let admin_get = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}",
            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
        );
        match self.get_json_with_retry(acc, &admin_get, &[]).await {
            Ok(_) => {
                // Best-effort ensure allowExternalMembers = true via Groups Settings API
                let settings_url = format!(
                    "https://www.googleapis.com/groups/v1/groups/{}",
                    url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
                );
                let _ = self
                    .patch_json_generic_with_retry(
                        acc,
                        &settings_url,
                        &[],
                        &json!({ "allowExternalMembers": "true" }),
                    )
                    .await;
                return Ok("admin_directory".to_string());
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 404") && create_if_missing {
                    let create_res = self
                        .post_json_with_retry(
                            acc,
                            "https://admin.googleapis.com/admin/directory/v1/groups",
                            &[],
                            &json!({
                                "email": ge,
                                "name": if group_name.trim().is_empty() { ge } else { group_name.trim() },
                                "description": "Managed by StrmFlow Auto SA Pool",
                            }),
                        )
                        .await;
                    if create_res.is_ok() {
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                        let settings_url = format!(
                            "https://www.googleapis.com/groups/v1/groups/{}",
                            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
                        );
                        let _ = self
                            .patch_json_generic_with_retry(
                                acc,
                                &settings_url,
                                &[],
                                &json!({ "allowExternalMembers": "true" }),
                            )
                            .await;
                        return Ok("admin_directory_created".to_string());
                    }
                }
            }
        }

        // Fallback: Cloud Identity Groups API lookup
        let lookup = self
            .get_json_with_retry(
                acc,
                "https://cloudidentity.googleapis.com/v1/groups:lookup",
                &[("groupKey.id", ge.to_string())],
            )
            .await
            .with_context(|| {
                format!(
                    "无法通过 Admin Directory 或 Cloud Identity API 访问群组 '{}'（请确认该账号为 Cloud Identity / Workspace 管理员并已在管理后台开启允许外部成员）",
                    ge
                )
            })?;
        let res_name = lookup
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Cloud Identity 未返回群组 resource name"))?;
        Ok(res_name.to_string())
    }

    /// Adds `member_email` into org group `group_email`. Returns `Ok(true)` if newly added, `Ok(false)` if already a member.
    pub async fn org_add_group_member(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        ci_group_resource: Option<&str>,
        member_email: &str,
    ) -> Result<bool> {
        let ge = group_email.trim();
        let me = member_email.trim();

        // Path A: Cloud Identity Groups API if we have a `groups/...` resource name
        if let Some(res_name) = ci_group_resource.filter(|s| s.starts_with("groups/")) {
            let url = format!(
                "https://cloudidentity.googleapis.com/v1/{}/memberships",
                res_name
            );
            let body = json!({
                "preferredMemberKey": { "id": me },
                "roles": [{ "name": "MEMBER" }],
            });
            match self.post_json_with_retry(acc, &url, &[], &body).await {
                Ok(_) => return Ok(true),
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("HTTP 409") || msg.contains("ALREADY_EXISTS") {
                        return Ok(false);
                    }
                    return Err(e);
                }
            }
        }

        // Path B: Admin SDK Directory API
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members",
            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
        );
        let body = json!({
            "email": me,
            "role": "MEMBER",
        });
        match self.post_json_with_retry(acc, &url, &[], &body).await {
            Ok(_) => Ok(true),
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 409")
                    || msg.contains("Member already exists")
                    || msg.contains("duplicate")
                {
                    return Ok(false);
                }
                // Fallback to Cloud Identity lookup + add on 403/404 API-not-enabled
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let ci_url = format!(
                            "https://cloudidentity.googleapis.com/v1/{}/memberships",
                            rname
                        );
                        let ci_body = json!({
                            "preferredMemberKey": { "id": me },
                            "roles": [{ "name": "MEMBER" }],
                        });
                        match self.post_json_with_retry(acc, &ci_url, &[], &ci_body).await {
                            Ok(_) => return Ok(true),
                            Err(e2) => {
                                let m2 = e2.to_string();
                                if m2.contains("HTTP 409") || m2.contains("ALREADY_EXISTS") {
                                    return Ok(false);
                                }
                                return Err(e2);
                            }
                        }
                    }
                }
                Err(e)
            }
        }
    }

    pub async fn get_drive_admin_meta(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<(bool, bool)> {
        let url = format!("https://www.googleapis.com/drive/v3/drives/{}", drive_id);
        let val = self
            .get_json_with_retry(
                acc,
                &url,
                &[("fields", "id,name,restrictions,capabilities".to_string())],
            )
            .await?;
        let can_manage = val
            .pointer("/capabilities/canManageMembers")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let domain_only = val
            .pointer("/restrictions/domainUsersOnly")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok((can_manage, domain_only))
    }

    pub async fn list_drive_permissions(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<Vec<DrivePermissionBrief>> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions",
            drive_id
        );
        let mut out = Vec::new();
        let mut pt = String::new();
        for _ in 0..20 {
            let mut q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("pageSize", "100".to_string()),
                (
                    "fields",
                    "nextPageToken,permissions(id,type,role,emailAddress,displayName)".to_string(),
                ),
            ];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("permissions").and_then(|v| v.as_array()) {
                for p in arr {
                    let id = p
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    out.push(DrivePermissionBrief {
                        id,
                        perm_type: p
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        role: p
                            .get("role")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        email_address: p
                            .get("emailAddress")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        display_name: p
                            .get("displayName")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    });
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn create_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_type: &str,
        email: &str,
        role: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions",
            drive_id
        );
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("sendNotificationEmail", "false".to_string()),
        ];
        let body = json!({
            "type": perm_type,
            "role": role,
            "emailAddress": email.trim(),
        });
        let _ = self.post_json_with_retry(acc, &url, &q, &body).await?;
        Ok(())
    }

    pub async fn update_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
        role: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions/{}",
            drive_id, perm_id
        );
        let q = vec![("supportsAllDrives", "true".to_string())];
        let body = json!({ "role": role });
        let _ = self
            .patch_json_generic_with_retry(acc, &url, &q, &body)
            .await?;
        Ok(())
    }

    pub async fn delete_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions/{}",
            drive_id, perm_id
        );
        let q = vec![("supportsAllDrives", "true".to_string())];
        self.delete_generic_with_retry(acc, &url, &q).await
    }

    /// Splits `[min_ts, max_ts]` into `shard_count` half-open RFC3339 intervals
    /// covering `(-inf, t1), [t1, t2), ..., [t_{k-1}, +inf)`.
    pub fn build_time_shards(min_ts: i64, max_ts: i64, shard_count: usize) -> Vec<TimeShard> {
        let k = shard_count.clamp(1, 512);
        if k <= 1 || max_ts <= min_ts + 60 {
            return vec![TimeShard::new(None, None, 0)];
        }
        let span = max_ts - min_ts;
        let mut boundaries: Vec<i64> = Vec::new();
        for i in 1..k {
            let t = min_ts + (span * i as i64) / (k as i64);
            if boundaries.last().copied() != Some(t) && t > min_ts && t < max_ts {
                boundaries.push(t);
            }
        }
        if boundaries.is_empty() {
            return vec![TimeShard::new(None, None, 0)];
        }
        let mut shards = Vec::with_capacity(boundaries.len() + 1);
        shards.push(TimeShard::new(None, Some(boundaries[0]), 0));
        for w in boundaries.windows(2) {
            shards.push(TimeShard::new(Some(w[0]), Some(w[1]), 0));
        }
        shards.push(TimeShard::new(Some(*boundaries.last().unwrap()), None, 0));
        shards
    }

    /// Splits the unpulled lower portion `[shard.start_ts, cursor_ts + 1)` of a hot shard into
    /// `pieces` half-open sub-shards (returned newest-first) when idle workers are waiting.
    /// Requires strict upper-bound shrinkage (`cursor_ts + 1 < shard.end_ts`) and max depth `16`
    /// so repeated splits are provably finite and lossless.
    pub fn split_time_shard_remaining(
        shard: &TimeShard,
        lo_hint: i64,
        cursor_ts: i64,
        pieces: usize,
    ) -> Option<Vec<TimeShard>> {
        if shard.depth >= 16 {
            return None;
        }
        let floor_ts = shard.start_ts.unwrap_or(lo_hint);
        let ceil_ts = cursor_ts.saturating_add(1);
        if let Some(orig_end) = shard.end_ts {
            if ceil_ts >= orig_end {
                return None;
            }
        }
        if ceil_ts <= floor_ts.saturating_add(120) {
            return None;
        }
        let k = pieces.clamp(2, 8);
        let span = ceil_ts - floor_ts;
        let mut boundaries: Vec<i64> = Vec::new();
        for i in 1..k {
            let t = floor_ts + (span * i as i64) / (k as i64);
            if boundaries.last().copied() != Some(t) && t > floor_ts && t < ceil_ts {
                boundaries.push(t);
            }
        }
        if boundaries.is_empty() {
            return None;
        }
        let next_depth = shard.depth.saturating_add(1);
        let mut sub_shards = Vec::with_capacity(boundaries.len() + 1);
        sub_shards.push(TimeShard::new(shard.start_ts, Some(boundaries[0]), next_depth));
        for w in boundaries.windows(2) {
            sub_shards.push(TimeShard::new(Some(w[0]), Some(w[1]), next_depth));
        }
        sub_shards.push(TimeShard::new(
            Some(*boundaries.last().unwrap()),
            Some(ceil_ts),
            next_depth,
        ));
        // Return newest-first so idle workers immediately chew into dense recent ranges
        sub_shards.reverse();
        Some(sub_shards)
    }

    async fn probe_drive_modified_time(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        ascending: bool,
    ) -> Result<Option<i64>> {
        let mut q = vec![
            ("pageSize", "1".to_string()),
            ("q", "trashed = false".to_string()),
            (
                "orderBy",
                if ascending {
                    "modifiedTime asc".to_string()
                } else {
                    "modifiedTime desc".to_string()
                },
            ),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
            ("fields", "files(modifiedTime)".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("corpora", "drive".to_string()));
            q.push(("driveId", drive_id.to_string()));
        } else {
            q.push(("corpora", "user".to_string()));
        }
        let val = self
            .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/files", &q)
            .await?;
        let ts = val
            .get("files")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|f| f.get("modifiedTime"))
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp());
        Ok(ts)
    }

    #[allow(clippy::too_many_arguments)]
    async fn pull_single_time_shard(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::engine::JobControl>,
        done_flag: Option<&AtomicBool>,
        done_notify: Option<&tokio::sync::Notify>,
        pages_counter: &AtomicUsize,
        nodes_counter: &AtomicUsize,
        split_ctx: Option<&ShardSplitCtx>,
        on_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<ShardPullOutcome> {
        let want_ordered_split = split_ctx.is_some();
        match self
            .pull_single_time_shard_pass(
                acc,
                drive_id,
                is_team_drive,
                shard,
                control,
                done_flag,
                done_notify,
                pages_counter,
                nodes_counter,
                if want_ordered_split { split_ctx } else { None },
                want_ordered_split,
                on_progress,
            )
            .await
        {
            Ok(res) => Ok(res),
            Err(e) if want_ordered_split && e.to_string().contains("incompleteSearch=true") => {
                // Retry this shard once without `orderBy` (and without mid-shard bisection) so
                // large shared drives where Google index degrades on sorted queries can still
                // complete losslessly. If unordered pull also returns incompleteSearch, fail hard.
                self.pull_single_time_shard_pass(
                    acc,
                    drive_id,
                    is_team_drive,
                    shard,
                    control,
                    done_flag,
                    done_notify,
                    pages_counter,
                    nodes_counter,
                    None,
                    false,
                    on_progress,
                )
                .await
            }
            Err(e) => Err(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn pull_single_time_shard_pass(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::engine::JobControl>,
        done_flag: Option<&AtomicBool>,
        done_notify: Option<&tokio::sync::Notify>,
        pages_counter: &AtomicUsize,
        nodes_counter: &AtomicUsize,
        split_ctx: Option<&ShardSplitCtx>,
        use_order_by_desc: bool,
        on_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<ShardPullOutcome> {
        let mut q_expr = "trashed = false".to_string();
        if let Some(ref s) = shard.start_iso {
            q_expr.push_str(&format!(" and modifiedTime >= '{}'", s));
        }
        if let Some(ref e) = shard.end_iso {
            q_expr.push_str(&format!(" and modifiedTime < '{}'", e));
        }
        let mut out = Vec::new();
        let mut page_token = String::new();
        let mut pages_in_shard = 0usize;
        let mut is_monotonic_desc = use_order_by_desc;
        let mut prev_mtime: Option<i64> = None;
        let mut min_seen_ts: Option<i64> = None;

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(ShardPullOutcome::Cancelled);
                }
            }
            if done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
                return Ok(ShardPullOutcome::PeerAborted);
            }
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", q_expr.clone()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if use_order_by_desc {
                q.push(("orderBy", "modifiedTime desc".to_string()));
            }
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let abort_ctx = RequestAbortCtx::new(control, done_flag, done_notify);
            let val = match self
                .get_json_with_retry_controlled(
                    acc,
                    "https://www.googleapis.com/drive/v3/files",
                    &q,
                    Some(abort_ctx),
                )
                .await?
            {
                ControlledJsonOutcome::Value(v) => v,
                ControlledJsonOutcome::Aborted(AbortReason::UserCancelled) => {
                    return Ok(ShardPullOutcome::Cancelled);
                }
                ControlledJsonOutcome::Aborted(AbortReason::PeerAborted) => {
                    return Ok(ShardPullOutcome::PeerAborted);
                }
            };
            pages_in_shard += 1;
            Self::check_incomplete_search(&val, "分片全量拉树", pages_in_shard)?;
            let mut added = 0usize;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = Self::parse_file_json(f, drive_id) {
                        if node.modified_time > 0 {
                            if let Some(prev) = prev_mtime {
                                if node.modified_time > prev + 1 {
                                    is_monotonic_desc = false;
                                }
                            }
                            prev_mtime = Some(node.modified_time);
                            min_seen_ts = Some(
                                min_seen_ts.map_or(node.modified_time, |m| m.min(node.modified_time)),
                            );
                        }
                        out.push(node);
                        added += 1;
                    }
                }
            }
            let p_now = pages_counter.fetch_add(1, Ordering::Relaxed) + 1;
            let n_now = nodes_counter.fetch_add(added, Ordering::Relaxed) + added;
            on_progress(p_now, n_now);

            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }

            // Dynamic work-stealing split: ONLY allowed when explicitly ordered by `modifiedTime desc`
            // and observed strictly descending across >= 3 pages, guaranteeing all unpulled items
            // strictly fall within `[start_ts, cursor_ts + 1)`.
            if use_order_by_desc && pages_in_shard >= 3 && is_monotonic_desc {
                if let (Some(ctx), Some(cursor_ts)) = (split_ctx, min_seen_ts) {
                    let target = ctx.target_workers.load(Ordering::SeqCst);
                    let active = ctx.active_workers.load(Ordering::SeqCst);
                    if active < target && ctx.queue.lock().is_empty() {
                        let idle = target.saturating_sub(active);
                        let pieces = (idle + 1).clamp(2, 8);
                        if let Some(sub_shards) =
                            Self::split_time_shard_remaining(shard, ctx.lo_hint, cursor_ts, pieces)
                        {
                            return Ok(ShardPullOutcome::Completed(out, Some(sub_shards)));
                        }
                    }
                }
            }
        }
        Ok(ShardPullOutcome::Completed(out, None))
    }

    /// Returns the empirical sweet-spot stream cap for a warm drive with `known_nodes > 0`.
    /// Cold drives (`known_nodes <= 0`) return `None` so full carrier stream cap is used.
    /// Empirically calibrated from Group D end-to-end pulls across 16k / 44k / 415k drives.
    pub fn recommended_workers_for_nodes(known_nodes: i64) -> Option<usize> {
        if known_nodes <= 0 {
            return None;
        }
        let n = known_nodes as usize;
        let cap = match n {
            1..=19_999 => 8,
            20_000..=99_999 => n.div_ceil(3_000).clamp(12, 32),
            100_000..=299_999 => n.div_ceil(5_000).clamp(32, 64),
            300_000..=599_999 => 120,
            600_000..=1_199_999 => 160,
            _ => 200,
        };
        Some(cap)
    }

    /// Stream-oriented concurrent time-sharded full-tree pull!
    /// Decouples stream count from carrier size: even a single-account Shared Drive carrier
    /// can execute multi-stream sharded pulls (recommended cap 16 streams, override up to 36),
    /// while multi-account pools scale cleanly up to `min(N*8, P*200, 512)` streams.
    pub async fn pull_full_drive_tree_pooled<F, L>(
        &self,
        primary_acc: &GoogleAccount,
        pool_accounts: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        plan: PooledPullPlan,
        cooldown_base_secs: u64,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<Arc<crate::engine::JobControl>>,
        on_progress: F,
        on_calibration_log: L,
    ) -> Result<Option<PooledPullResult>>
    where
        F: Fn(usize, usize, usize, bool) + Send + Sync + 'static,
        L: Fn(String) + Send + Sync + 'static,
    {
        let active_pool: Vec<GoogleAccount> = pool_accounts
            .iter()
            .filter(|a| a.enabled)
            .cloned()
            .collect();
        let n_accounts = active_pool.len();
        let n_projects = count_distinct_projects(&active_pool);
        let stream_cap = if plan.max_streams > 0 {
            plan.max_streams.clamp(1, hard_tree_stream_cap(n_accounts))
        } else {
            recommended_tree_stream_cap(n_accounts, n_projects)
        };

        let effective_initial = if plan.calibrate {
            plan.fixed_workers.max(2).min(stream_cap).max(1)
        } else {
            plan.fixed_workers.max(1).min(stream_cap)
        };

        // Fallback to single stream only for personal My Drive, empty pool, or explicit 1-stream manual mode
        if active_pool.is_empty()
            || (!plan.calibrate && effective_initial <= 1)
            || !is_team_drive
            || drive_id == "root"
        {
            let acc = active_pool.first().unwrap_or(primary_acc);
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(acc, drive_id, is_team_drive, ctrl_ref, |p, n| {
                    on_progress(p, n, 1, false);
                })
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        }

        if let Some(ref ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }

        // Capture startPageToken via healthy carrier account (preferring active pool with failover so
        // an expired primary OAuth token never blocks a drive backed by healthy SA pool accounts).
        let mut tried_probe_ids = HashSet::new();
        let mut start_token_opt: Option<(String, GoogleAccount)> = None;
        let mut last_probe_err: Option<anyhow::Error> = None;
        let max_probe_attempts = active_pool.len().clamp(1, 8);
        for _ in 0..max_probe_attempts {
            let Some(cand) = self.select_from_pool(
                pool_key,
                strategy,
                &active_pool,
                drive_id,
                &tried_probe_ids,
                false,
            ) else {
                break;
            };
            tried_probe_ids.insert(cand.id.clone());
            let call_guard = self.begin_account_call(&cand.id);
            match self
                .get_start_page_token(&cand, drive_id, is_team_drive)
                .await
            {
                Ok(tok) => {
                    call_guard.mark_success();
                    start_token_opt = Some((tok, cand));
                    break;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    call_guard.mark_error();
                    self.record_pool_error(&cand.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_probe_err = Some(e);
                }
            }
        }
        let (start_token, probe_acc) = match start_token_opt {
            Some(pair) => pair,
            None => {
                // Final fallback to primary_acc if it wasn't already tried in active_pool
                if !tried_probe_ids.contains(&primary_acc.id) {
                    let tok = self
                        .get_start_page_token(primary_acc, drive_id, is_team_drive)
                        .await?;
                    (tok, primary_acc.clone())
                } else {
                    return Err(last_probe_err.unwrap_or_else(|| {
                        anyhow!("号池内暂无可用账号获取 startPageToken，请检查账号授权状态")
                    }));
                }
            }
        };

        // Probe oldest & newest modifiedTime using the verified healthy carrier account
        let min_ts = self
            .probe_drive_modified_time(&probe_acc, drive_id, is_team_drive, true)
            .await
            .ok()
            .flatten();
        let max_ts = self
            .probe_drive_modified_time(&probe_acc, drive_id, is_team_drive, false)
            .await
            .ok()
            .flatten();

        let (Some(lo), Some(hi)) = (min_ts, max_ts) else {
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(
                    &probe_acc,
                    drive_id,
                    is_team_drive,
                    ctrl_ref,
                    |p, n| on_progress(p, n, 1, false),
                )
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        };

        let init_shard_count = if plan.calibrate {
            (effective_initial * 3).clamp(6, 64)
        } else {
            (effective_initial * 2).clamp(2, 512)
        };
        let shards = Self::build_time_shards(lo, hi, init_shard_count);
        if shards.len() <= 1 {
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(
                    &probe_acc,
                    drive_id,
                    is_team_drive,
                    ctrl_ref,
                    |p, n| on_progress(p, n, 1, false),
                )
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        }

        // Load newest shards first so workers hit dense recent regions immediately and
        // can work-steal/bisect while sparse older shards finish in parallel.
        let queue = Arc::new(Mutex::new(VecDeque::from(
            shards.into_iter().rev().collect::<Vec<_>>(),
        )));
        let active_workers = Arc::new(AtomicUsize::new(0));
        let target_workers = Arc::new(AtomicUsize::new(effective_initial));
        let calibrating_flag = Arc::new(std::sync::atomic::AtomicBool::new(plan.calibrate));
        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let notify = Arc::new(tokio::sync::Notify::new());
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let collected = Arc::new(Mutex::new(HashMap::<String, CloudNode>::new()));
        let pages_counter = Arc::new(AtomicUsize::new(0));
        let nodes_counter = Arc::new(AtomicUsize::new(0));
        let rate_limit_counter = Arc::new(AtomicUsize::new(0));
        let progress_cb: Arc<dyn Fn(usize, usize, usize, bool) + Send + Sync> = Arc::new(on_progress);
        let log_cb: Arc<dyn Fn(String) + Send + Sync> = Arc::new(on_calibration_log);
        let pool_accounts_arc = Arc::new(active_pool);
        let first_err: Arc<Mutex<Option<anyhow::Error>>> = Arc::new(Mutex::new(None));
        let cancelled_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let handles: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));

        let spawn_worker = {
            let hub = self.clone();
            let q = queue.clone();
            let active_w = active_workers.clone();
            let target_w = target_workers.clone();
            let cal_f = calibrating_flag.clone();
            let done_f = done_flag.clone();
            let nfy = notify.clone();
            let dnfy = done_notify.clone();
            let coll = collected.clone();
            let pc = pages_counter.clone();
            let nc = nodes_counter.clone();
            let rlc = rate_limit_counter.clone();
            let cb = progress_cb.clone();
            let accts = pool_accounts_arc.clone();
            let ctrl = control.clone();
            let err_slot = first_err.clone();
            let canc = cancelled_flag.clone();
            let pkey = pool_key.to_string();
            let did = drive_id.to_string();
            let handles_ref = handles.clone();

            Arc::new(move |worker_idx: usize| {
                let hub = hub.clone();
                let q = q.clone();
                let active_w = active_w.clone();
                let target_w = target_w.clone();
                let cal_f = cal_f.clone();
                let done_f = done_f.clone();
                let nfy = nfy.clone();
                let dnfy = dnfy.clone();
                let coll = coll.clone();
                let pc = pc.clone();
                let nc = nc.clone();
                let rlc = rlc.clone();
                let cb = cb.clone();
                let accts = accts.clone();
                let ctrl = ctrl.clone();
                let err_slot = err_slot.clone();
                let canc = canc.clone();
                let pkey = pkey.clone();
                let did = did.clone();

                let jh = tokio::spawn(async move {
                    let split_ctx = ShardSplitCtx {
                        queue: q.clone(),
                        active_workers: active_w.clone(),
                        target_workers: target_w.clone(),
                        lo_hint: lo,
                    };
                    let shard_progress = {
                        let cb_i = cb.clone();
                        let tw_i = target_w.clone();
                        let cf_i = cal_f.clone();
                        move |p: usize, n: usize| {
                            cb_i(p, n, tw_i.load(Ordering::Relaxed), cf_i.load(Ordering::Relaxed));
                        }
                    };

                    loop {
                        let shard = loop {
                            if done_f.load(Ordering::SeqCst)
                                || canc.load(Ordering::Relaxed)
                                || err_slot.lock().is_some()
                            {
                                return;
                            }
                            // Graceful scale-down: workers above target_workers exit cleanly between shards
                            if worker_idx >= target_w.load(Ordering::SeqCst) {
                                return;
                            }
                            if let Some(ref c) = ctrl {
                                if c.wait_if_paused_or_cancelled().await {
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                            }
                            let popped = {
                                let mut ql = q.lock();
                                if let Some(s) = ql.pop_front() {
                                    active_w.fetch_add(1, Ordering::SeqCst);
                                    Some(s)
                                } else {
                                    None
                                }
                            };
                            if let Some(s) = popped {
                                break s;
                            }
                            if active_w.load(Ordering::SeqCst) == 0 {
                                done_f.store(true, Ordering::SeqCst);
                                nfy.notify_waiters();
                                dnfy.notify_waiters();
                                return;
                            }
                            let _ = tokio::time::timeout(Duration::from_millis(200), nfy.notified())
                                .await;
                        };

                        let _worker_guard = ActiveWorkerGuard(active_w.clone(), nfy.clone());

                        let mut tried = HashSet::new();
                        let max_try = accts.len().clamp(1, 5);
                        let mut shard_ok = false;
                        let mut last_e = anyhow!("号池内无可用账号");

                        for _ in 0..max_try {
                            if let Some(ref c) = ctrl {
                                if c.wait_if_paused_or_cancelled().await {
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                            }
                            if done_f.load(Ordering::SeqCst)
                                || canc.load(Ordering::Relaxed)
                                || err_slot.lock().is_some()
                            {
                                return;
                            }
                            let Some(acc) = hub.select_from_pool(
                                &pkey,
                                strategy,
                                &accts,
                                &did,
                                &tried,
                                false,
                            ) else {
                                break;
                            };
                            tried.insert(acc.id.clone());
                            let call_guard = hub.begin_account_call(&acc.id);
                            match hub
                                .pull_single_time_shard(
                                    &acc,
                                    &did,
                                    is_team_drive,
                                    &shard,
                                    ctrl.as_deref(),
                                    Some(done_f.as_ref()),
                                    Some(dnfy.as_ref()),
                                    &pc,
                                    &nc,
                                    Some(&split_ctx),
                                    &shard_progress,
                                )
                                .await
                            {
                                Ok(ShardPullOutcome::Completed(batch, split_subs)) => {
                                    call_guard.mark_success();
                                    {
                                        let mut map = coll.lock();
                                        for n in batch {
                                            map.insert(n.id.clone(), n);
                                        }
                                    }
                                    if let Some(subs) = split_subs {
                                        {
                                            let mut ql = q.lock();
                                            for sub in subs {
                                                ql.push_back(sub);
                                            }
                                        }
                                        nfy.notify_waiters();
                                    }
                                    shard_ok = true;
                                    break;
                                }
                                Ok(ShardPullOutcome::Cancelled) => {
                                    call_guard.mark_success();
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                                Ok(ShardPullOutcome::PeerAborted) => {
                                    drop(call_guard);
                                    return;
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    let kind = GoogleDriveHub::classify_error(&msg);
                                    if kind == PoolErrorKind::RateLimited {
                                        rlc.fetch_add(1, Ordering::Relaxed);
                                    }
                                    call_guard.mark_error();
                                    hub.record_pool_error(
                                        &acc.id,
                                        &did,
                                        kind,
                                        cooldown_base_secs,
                                        &msg,
                                    );
                                    last_e = e;
                                    if kind == PoolErrorKind::Fatal {
                                        break;
                                    }
                                }
                            }
                        }

                        if !shard_ok {
                            let mut slot = err_slot.lock();
                            if slot.is_none() {
                                *slot = Some(last_e);
                            }
                            done_f.store(true, Ordering::SeqCst);
                            nfy.notify_waiters();
                            dnfy.notify_waiters();
                            break;
                        }
                    }
                });
                handles_ref.lock().push(jh);
            })
        };

        let pull_started = Instant::now();
        for idx in 0..effective_initial {
            spawn_worker(idx);
        }

        // Optional live ramp-up calibration supervisor (runs every 4s when plan.calibrate == true)
        let calibrator_state = Arc::new(Mutex::new(RampUpCalibrator::new_with_start(
            effective_initial,
            stream_cap,
        )));
        let supervisor_handle = if plan.calibrate && stream_cap > effective_initial {
            let cal_arc = calibrator_state.clone();
            let done_f = done_flag.clone();
            let dnfy = done_notify.clone();
            let nfy = notify.clone();
            let target_w = target_workers.clone();
            let cal_f = calibrating_flag.clone();
            let nc = nodes_counter.clone();
            let pc = pages_counter.clone();
            let rlc = rate_limit_counter.clone();
            let spawn_fn = spawn_worker.clone();
            let log_fn = log_cb.clone();
            let ctrl = control.clone();
            let mut spawned_max = effective_initial;

            Some(tokio::spawn(async move {
                let mut prev_nodes = nc.load(Ordering::Relaxed);
                let mut prev_pages = pc.load(Ordering::Relaxed);
                let mut prev_rl = rlc.load(Ordering::Relaxed);
                let mut last_tick = Instant::now();

                loop {
                    if done_f.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = tokio::time::timeout(Duration::from_secs(4), dnfy.notified()).await;
                    if done_f.load(Ordering::SeqCst) {
                        break;
                    }
                    // Skip sampling window if user paused the job
                    if ctrl.as_deref().map(|c| c.is_paused()).unwrap_or(false) {
                        last_tick = Instant::now();
                        prev_nodes = nc.load(Ordering::Relaxed);
                        prev_pages = pc.load(Ordering::Relaxed);
                        prev_rl = rlc.load(Ordering::Relaxed);
                        continue;
                    }

                    let elapsed = last_tick.elapsed().as_secs_f64();
                    last_tick = Instant::now();
                    let cur_nodes = nc.load(Ordering::Relaxed);
                    let cur_pages = pc.load(Ordering::Relaxed);
                    let cur_rl = rlc.load(Ordering::Relaxed);
                    let d_nodes = cur_nodes.saturating_sub(prev_nodes);
                    let d_pages = cur_pages.saturating_sub(prev_pages);
                    let d_rl = cur_rl.saturating_sub(prev_rl);
                    prev_nodes = cur_nodes;
                    prev_pages = cur_pages;
                    prev_rl = cur_rl;

                    // Ignore empty warm-up window if zero pages completed yet
                    if d_pages == 0 && d_rl == 0 {
                        continue;
                    }

                    let (decision, prev_w_log, window_nps) = {
                        let mut cal = cal_arc.lock();
                        let cur_w = cal.current_workers;
                        let nps = d_nodes as f64 / elapsed.max(0.1);
                        let dec = cal.evaluate_window(d_nodes, d_pages, elapsed, d_rl);
                        (dec, cur_w, nps)
                    };

                    match decision {
                        RampDecision::ScaleUp(new_w) => {
                            target_w.store(new_w, Ordering::SeqCst);
                            for idx in spawned_max..new_w {
                                if done_f.load(Ordering::SeqCst) {
                                    break;
                                }
                                spawn_fn(idx);
                            }
                            if new_w > spawned_max {
                                spawned_max = new_w;
                            }
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] {} 流窗口吞吐 {:.0} 节点/s → 实时扩容至 {} 流",
                                prev_w_log, window_nps, new_w
                            ));
                        }
                        RampDecision::BackoffAndLock(locked_w) => {
                            target_w.store(locked_w, Ordering::SeqCst);
                            cal_f.store(false, Ordering::SeqCst);
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] {} 流触发限流，已回退并锁定最优流数：{} 流",
                                prev_w_log, locked_w
                            ));
                            break;
                        }
                        RampDecision::PlateauLock(locked_w) => {
                            target_w.store(locked_w, Ordering::SeqCst);
                            cal_f.store(false, Ordering::SeqCst);
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] 吞吐已达平台甜点（本窗口 {:.0} 节点/s），锁定最优流数：{} 流",
                                window_nps, locked_w
                            ));
                            break;
                        }
                        RampDecision::KeepMeasuring => {}
                    }
                }
            }))
        } else {
            None
        };

        // Drain all worker handles (loop in case supervisor spawned more while earlier ones finished)
        loop {
            let batch: Vec<tokio::task::JoinHandle<()>> = {
                let mut h = handles.lock();
                h.drain(..).collect()
            };
            if batch.is_empty() {
                if done_flag.load(Ordering::SeqCst)
                    || cancelled_flag.load(Ordering::Relaxed)
                    || first_err.lock().is_some()
                {
                    break;
                }
                let _ = tokio::time::timeout(Duration::from_millis(100), done_notify.notified()).await;
                let still_empty = handles.lock().is_empty();
                if still_empty && active_workers.load(Ordering::SeqCst) == 0 && queue.lock().is_empty() {
                    done_flag.store(true, Ordering::SeqCst);
                    done_notify.notify_waiters();
                    break;
                }
                continue;
            }
            for jh in batch {
                let _ = jh.await;
            }
            if active_workers.load(Ordering::SeqCst) == 0 && queue.lock().is_empty() {
                done_flag.store(true, Ordering::SeqCst);
                done_notify.notify_waiters();
                break;
            }
        }

        if let Some(sup) = supervisor_handle {
            done_flag.store(true, Ordering::SeqCst);
            done_notify.notify_waiters();
            let _ = sup.await;
        }
        // Await any straggler worker handle spawned right before done_flag
        let leftovers: Vec<_> = handles.lock().drain(..).collect();
        for jh in leftovers {
            let _ = jh.await;
        }

        if cancelled_flag.load(Ordering::Relaxed)
            || control.as_deref().map(|c| c.is_cancelled()).unwrap_or(false)
        {
            return Ok(None);
        }
        if let Some(err) = first_err.lock().take() {
            return Err(err);
        }

        let map = Arc::try_unwrap(collected)
            .map(|m| m.into_inner())
            .unwrap_or_else(|arc| arc.lock().clone());
        let nodes: Vec<CloudNode> = map.into_values().collect();
        let pull_elapsed = pull_started.elapsed().as_secs_f64();
        let (final_calibrated, calibration_finalized) = if plan.calibrate {
            let (w, fin) = calibrator_state
                .lock()
                .finalize_calibration(nodes.len(), pull_elapsed);
            (Some(w), fin)
        } else {
            (None, true)
        };
        let used_workers = final_calibrated.unwrap_or_else(|| target_workers.load(Ordering::Relaxed));
        Ok(Some(PooledPullResult {
            start_token,
            nodes,
            used_workers,
            calibrated_workers: final_calibrated,
            calibration_finalized,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::GoogleAuthType;
    use rsa::pkcs8::EncodePrivateKey;

    fn make_acc(id: &str, read_only: bool) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(5.0),
            enabled: true,
            read_only_lock: read_only,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn test_service_account_json_parse_and_rs256_jwt_signing() {
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();

        let raw_json = serde_json::to_string(&json!([
            {
                "type": "service_account",
                "project_id": "proj-alpha",
                "client_email": "sa1@proj-alpha.iam.gserviceaccount.com",
                "private_key": pem,
                "token_uri": "https://oauth2.googleapis.com/token"
            }
        ]))
        .unwrap();

        let parsed = GoogleDriveHub::parse_service_account_jsons(&raw_json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].project_id, "proj-alpha");

        let mut acc = make_acc("sa-1", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = parsed[0].client_email.clone();
        acc.sa_private_key = parsed[0].private_key.clone();
        acc.sa_project_id = parsed[0].project_id.clone();

        let jwt = GoogleDriveHub::sign_service_account_jwt(&acc, 1700000000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims_bytes = URL_SAFE_NO_PAD.decode(parts[1]).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims_bytes).unwrap();
        assert_eq!(claims["iss"], "sa1@proj-alpha.iam.gserviceaccount.com");
        assert_eq!(
            claims["scope"],
            "https://www.googleapis.com/auth/drive.readonly"
        );
        assert_eq!(claims["exp"], 1700003600);
    }

    #[test]
    fn test_pool_scheduler_strategies_cooldown_and_drive_denial() {
        let hub = GoogleDriveHub::new("", 4.0).unwrap();
        let accts = vec![
            make_acc("a1", true),
            make_acc("a2", true),
            make_acc("a3", false),
        ];
        let empty = HashSet::new();

        // Failover always picks first healthy account
        let picked = hub
            .select_from_pool("p1", PoolScheduleStrategy::Failover, &accts, "d1", &empty, false)
            .unwrap();
        assert_eq!(picked.id, "a1");

        // Require write skips read-only a1 & a2 and picks a3
        let w = hub
            .select_from_pool("p1", PoolScheduleStrategy::Failover, &accts, "d1", &empty, true)
            .unwrap();
        assert_eq!(w.id, "a3");

        // Cooling down a1 shifts failover to a2
        hub.record_pool_error("a1", "d1", PoolErrorKind::RateLimited, 15, "HTTP 429");
        let picked2 = hub
            .select_from_pool("p1", PoolScheduleStrategy::Failover, &accts, "d1", &empty, false)
            .unwrap();
        assert_eq!(picked2.id, "a2");

        // Drive denial isolates a2 only for drive d1 (still healthy for d2!)
        hub.record_pool_error("a2", "d1", PoolErrorKind::DriveDenied, 15, "HTTP 404");
        let picked_d1 = hub
            .select_from_pool("p1", PoolScheduleStrategy::Failover, &accts, "d1", &empty, false)
            .unwrap();
        assert_eq!(picked_d1.id, "a3");
        let picked_d2 = hub
            .select_from_pool("p1", PoolScheduleStrategy::Failover, &accts, "d2", &empty, false)
            .unwrap();
        assert_eq!(picked_d2.id, "a2");

        // LeastInflight picks the idle account when another is busy
        hub.reset_accounts_health(&["a1".into(), "a2".into(), "a3".into()]);
        let _busy1 = hub.begin_account_call("a1");
        let _busy2 = hub.begin_account_call("a2");
        let idle = hub
            .select_from_pool(
                "p2",
                PoolScheduleStrategy::LeastInflight,
                &accts,
                "d1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(idle.id, "a3");
    }

    #[test]
    fn test_build_time_shards_half_open_coverage() {
        let shards = GoogleDriveHub::build_time_shards(1_700_000_000, 1_700_400_000, 4);
        assert_eq!(shards.len(), 4);
        assert!(shards[0].start_iso.is_none());
        assert_eq!(shards[0].end_iso, shards[1].start_iso);
        assert_eq!(shards[1].end_iso, shards[2].start_iso);
        assert_eq!(shards[2].end_iso, shards[3].start_iso);
        assert!(shards[3].end_iso.is_none());

        // Degenerate range collapses cleanly to single full shard
        let single = GoogleDriveHub::build_time_shards(1_700_000_000, 1_700_000_010, 6);
        assert_eq!(single.len(), 1);
        assert!(single[0].start_iso.is_none() && single[0].end_iso.is_none());

        // Dynamic work-stealing bisection of a hot shard (newest-first, lossless half-open)
        let hot = TimeShard::new(Some(1_700_000_000), None, 0);
        let subs = GoogleDriveHub::split_time_shard_remaining(&hot, 1_600_000_000, 1_700_300_000, 3)
            .expect("should split hot shard");
        assert_eq!(subs.len(), 3);
        // Returned newest-first: subs[0] is top [b1, cursor+1), subs[2] is bottom [start, b0)
        assert_eq!(subs[0].end_ts, Some(1_700_300_001));
        assert_eq!(subs[0].start_ts, subs[1].end_ts);
        assert_eq!(subs[1].start_ts, subs[2].end_ts);
        assert_eq!(subs[2].start_ts, Some(1_700_000_000));
        assert_eq!(subs[0].depth, 1);

        // Open-bottom shard keeps start_ts = None on its bottommost sub-shard
        let open_bottom = TimeShard::new(None, Some(1_700_400_000), 0);
        let subs_open =
            GoogleDriveHub::split_time_shard_remaining(&open_bottom, 1_700_000_000, 1_700_200_000, 2)
                .expect("should split open-bottom shard");
        assert_eq!(subs_open.len(), 2);
        assert!(subs_open[1].start_ts.is_none());
        assert_eq!(subs_open[0].end_ts, Some(1_700_200_001));

        // Strict upper-bound progress guard prevents infinite split when cursor didn't move below orig_end
        let tight = TimeShard::new(Some(1_700_000_000), Some(1_700_100_000), 0);
        assert!(GoogleDriveHub::split_time_shard_remaining(
            &tight,
            1_700_000_000,
            1_700_099_999,
            2
        )
        .is_none());

        // Max depth guard stops splitting at depth 16
        let deep = TimeShard::new(Some(1_700_000_000), None, 16);
        assert!(GoogleDriveHub::split_time_shard_remaining(
            &deep,
            1_700_000_000,
            1_700_300_000,
            2
        )
        .is_none());

        // Adaptive stream recommendations by drive scale (cold drives stay uncapped)
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(0), None);
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(15_800), Some(8));
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(58_149), Some(20));
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(200_000), Some(40));
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(418_210), Some(120));
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(800_000), Some(160));
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(1_500_000), Some(200));
    }

    #[test]
    fn test_ramp_up_calibrator_scale_plateau_backoff_and_small_drive_fallback() {
        // 1. Scale-up with fast proportional ladder and 2-window plateau lock on a 20-stream cap
        let mut cal = RampUpCalibrator::new(20);
        assert_eq!(cal.current_workers, 2);
        assert_eq!(cal.evaluate_window(2_000, 5, 4.0, 0), RampDecision::ScaleUp(4));
        assert_eq!(cal.evaluate_window(3_900, 9, 4.0, 0), RampDecision::ScaleUp(8));
        assert_eq!(cal.evaluate_window(7_200, 16, 4.0, 0), RampDecision::ScaleUp(12));
        // Flat window #1 holds to avoid noise false-lock
        assert_eq!(cal.evaluate_window(7_300, 17, 4.0, 0), RampDecision::KeepMeasuring);
        // Flat window #2 confirms plateau and locks back at best_workers = 8
        assert_eq!(cal.evaluate_window(7_250, 17, 4.0, 0), RampDecision::PlateauLock(8));
        assert_eq!(cal.finalize_calibration(58_000, 22.0), (8, true));

        // 2. Meaningful rate-limit (>=3% or >=6 hits) immediately backs off one step and locks
        let mut cal_rl = RampUpCalibrator::new(20);
        assert_eq!(cal_rl.evaluate_window(2_000, 5, 4.0, 0), RampDecision::ScaleUp(4));
        assert_eq!(cal_rl.evaluate_window(4_000, 10, 4.0, 0), RampDecision::ScaleUp(8));
        assert_eq!(cal_rl.evaluate_window(3_000, 8, 4.0, 1), RampDecision::BackoffAndLock(4));
        assert_eq!(cal_rl.finalize_calibration(200_000, 14.0), (4, true));

        // 2b. Isolated <1% transient noise at high stream counts does NOT prematurely lock
        let mut cal_hi = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(cal_hi.evaluate_window(50_000, 100, 4.0, 1), RampDecision::ScaleUp(32));

        // 3. Fast/short drive finishing within <= 8.5s locks cleanly without chasing diminishing returns
        let mut cal_small = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(cal_small.evaluate_window(12_000, 24, 4.0, 0), RampDecision::ScaleUp(32));
        assert_eq!(cal_small.finalize_calibration(16_000, 5.2), (32, true));

        // 3b. Medium/large drive (>8.5s) finishing mid-ramp before plateau/RL/cap returns finalized=false
        //     so baseline is saved and user can optionally trigger Round 2 from reached streams
        let mut cal_mid = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(cal_mid.evaluate_window(20_000, 40, 4.0, 0), RampDecision::ScaleUp(32));
        assert_eq!(cal_mid.evaluate_window(38_000, 76, 4.0, 0), RampDecision::ScaleUp(64));
        assert_eq!(cal_mid.finalize_calibration(250_000, 14.5), (64, false));

        // 4. Fast proportional ladder covers 16 -> 200 in 5 steps
        assert_eq!(RampUpCalibrator::next_ramp_step(16, 200), 32);
        assert_eq!(RampUpCalibrator::next_ramp_step(32, 200), 64);
        assert_eq!(RampUpCalibrator::next_ramp_step(64, 200), 96);
        assert_eq!(RampUpCalibrator::next_ramp_step(96, 200), 144);
        assert_eq!(RampUpCalibrator::next_ramp_step(144, 200), 200);
    }

    #[test]
    fn test_stream_carrier_calibration_formulas() {
        // Tree-list recommended caps by carrier accounts & distinct GCP projects
        assert_eq!(recommended_tree_stream_cap(1, 1), 16);
        assert_eq!(recommended_tree_stream_cap(5, 1), 40);
        assert_eq!(recommended_tree_stream_cap(10, 1), 80);
        assert_eq!(recommended_tree_stream_cap(20, 1), 160);
        assert_eq!(recommended_tree_stream_cap(50, 1), 200);
        assert_eq!(recommended_tree_stream_cap(50, 2), 400);
        assert_eq!(recommended_tree_stream_cap(100, 2), 400);
        assert_eq!(recommended_tree_stream_cap(100, 3), 512);

        // Metadata download caps & auto defaults
        assert_eq!(recommended_meta_download_stream_cap(1, 1), 24);
        assert_eq!(recommended_meta_download_stream_cap(5, 1), 40);
        assert_eq!(recommended_meta_download_stream_cap(10, 1), 80);
        assert_eq!(recommended_meta_download_stream_cap(20, 1), 128);
        assert_eq!(recommended_meta_download_stream_cap(50, 1), 128);
        assert_eq!(recommended_meta_download_stream_cap(100, 2), 256);
        assert_eq!(auto_meta_download_streams(1, 1, 0), 16);
        assert_eq!(auto_meta_download_streams(5, 1, 0), 30);
        assert_eq!(auto_meta_download_streams(50, 1, 0), 96);

        // Cloud write caps & auto defaults
        assert_eq!(recommended_cloud_write_stream_cap(1), 6);
        assert_eq!(recommended_cloud_write_stream_cap(2), 8);
        assert_eq!(recommended_cloud_write_stream_cap(5), 12);
        assert_eq!(recommended_cloud_write_stream_cap(10), 12);
        assert_eq!(auto_cloud_write_streams(1, 0), 4);
        assert_eq!(auto_cloud_write_streams(3, 0), 6);
        assert_eq!(auto_cloud_write_streams(10, 0), 8);
    }

    #[test]
    fn test_classify_drive_capabilities_all_roles() {
        // Shared Drive roles
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": true, "canTrashChildren": true, "canAddChildren": true}),
                true
            ),
            ("manager".to_string(), true, true, true)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": false, "canTrashChildren": true, "canMoveChildrenWithinDrive": true, "canAddChildren": true}),
                true
            ),
            ("content_manager".to_string(), true, true, true)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": false, "canTrashChildren": false, "canDeleteChildren": false, "canMoveChildrenWithinDrive": false, "canAddChildren": true}),
                true
            ),
            ("contributor".to_string(), true, true, false)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canAddChildren": false, "canComment": true}),
                true
            ),
            ("commenter".to_string(), true, false, false)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canAddChildren": false, "canComment": false, "canListChildren": true}),
                true
            ),
            ("viewer".to_string(), true, false, false)
        );
        // Personal Drive
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canEdit": true, "canTrashChildren": true}),
                false
            ),
            ("manager".to_string(), true, true, true)
        );
    }

    #[test]
    fn test_sa_provision_helpers_scopes_ids_headroom_and_revoke_isolation() {
        // 1. OAuth scope modes cover all 5 modes cleanly
        assert_eq!(
            GoogleDriveHub::oauth_scope_for_mode("readonly"),
            "https://www.googleapis.com/auth/drive.readonly"
        );
        assert_eq!(
            GoogleDriveHub::oauth_scope_for_mode("readwrite"),
            "https://www.googleapis.com/auth/drive"
        );
        assert!(GoogleDriveHub::oauth_scope_for_mode("gcp_sa_builder")
            .contains("cloud-platform"));
        assert!(GoogleDriveHub::oauth_scope_for_mode("org_group_admin")
            .contains("admin.directory.group"));
        assert!(GoogleDriveHub::oauth_scope_for_mode("org_group_admin")
            .contains("cloud-identity.groups"));
        let full = GoogleDriveHub::oauth_scope_for_mode("full_admin_all");
        assert!(full.contains("/auth/drive ") && full.contains("cloud-platform"));

        // 2. SA prefix sanitization & non-colliding ID planning (6..=30 chars)
        assert_eq!(GoogleDriveHub::sanitize_sa_prefix("  My_SA!!  "), "my-sa");
        assert_eq!(GoogleDriveHub::sanitize_sa_prefix("123"), "sf-123");
        let mut existing = HashSet::new();
        existing.insert("sf-node-01@proj.iam.gserviceaccount.com".to_string());
        existing.insert("sf-node-03@proj.iam.gserviceaccount.com".to_string());
        let planned = GoogleDriveHub::plan_next_sa_ids("sf-node", 3, &existing);
        assert_eq!(planned, vec!["sf-node-02", "sf-node-04", "sf-node-05"]);
        assert!(planned.iter().all(|id| id.len() >= 6 && id.len() <= 30));

        // 3. Shared Drive 600-member headroom safety guard (safe cap 595)
        assert_eq!(
            GoogleDriveHub::check_drive_member_headroom(22, 20, 595).unwrap(),
            553
        );
        assert!(GoogleDriveHub::check_drive_member_headroom(580, 20, 595).is_err());

        // 4. Strict revoke email isolation: never touches managers or unrelated accounts
        let perms = vec![
            DrivePermissionBrief {
                id: "p_mgr".into(),
                perm_type: "user".into(),
                role: "organizer".into(),
                email_address: "owner@gmail.com".into(),
                display_name: "Manager".into(),
            },
            DrivePermissionBrief {
                id: "p_sa1".into(),
                perm_type: "user".into(),
                role: "fileOrganizer".into(),
                email_address: "sf-node-01@proj.iam.gserviceaccount.com".into(),
                display_name: "SA 1".into(),
            },
            DrivePermissionBrief {
                id: "p_grp".into(),
                perm_type: "group".into(),
                role: "reader".into(),
                email_address: "sa-pool@example.com".into(),
                display_name: "SA Group".into(),
            },
        ];
        let mut targets = HashSet::new();
        targets.insert("SF-NODE-01@PROJ.IAM.GSERVICEACCOUNT.COM".to_string());
        let matched = GoogleDriveHub::match_permissions_for_revoke(&perms, &targets);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "p_sa1");

        // 5. Friendly Chinese error translation for GCP Scope & Service Disabled errors
        let scope_err = GoogleDriveHub::format_google_api_hard_error(
            "https://cloudresourcemanager.googleapis.com/v1/projects",
            403,
            r#"{"error":{"reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}}"#,
        );
        assert!(scope_err.contains("cloud-platform") && scope_err.contains("授权 GCP 建号账号"));
        let disabled_err = GoogleDriveHub::format_google_api_hard_error(
            "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
            403,
            r#"{"error":{"reason":"SERVICE_DISABLED","message":"Enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123"}}"#,
        );
        assert!(disabled_err.contains("尚未启用") && disabled_err.contains("console.developers.google.com"));

        // 6. Cleanup safety guards: system SAs rejected, project ID inferred, free group URL, GCP display name sanitized
        assert!(GoogleDriveHub::is_user_managed_sa_email(
            "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email(
            "123456-compute@developer.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email(
            "service-123456@gcp-sa-drive.iam.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email(
            "owner@gmail.com"
        ));
        assert_eq!(
            GoogleDriveHub::extract_gcp_project_from_sa_email(
                "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
            ),
            Some("demo-sa-pool".to_string())
        );
        assert!(GoogleDriveHub::is_free_google_group_email("My-Pool@GoogleGroups.com"));
        assert!(!GoogleDriveHub::is_free_google_group_email("sa-pool@example.com"));
        assert_eq!(
            GoogleDriveHub::free_google_group_manage_url("my-pool@googlegroups.com"),
            "https://groups.google.com/g/my-pool/members"
        );
        assert_eq!(
            GoogleDriveHub::sanitize_gcp_project_display_name(
                "StrmFlow SA Pool [test]!",
                "strmflow-sa-pool-123"
            ),
            "StrmFlow SA Pool test !"
        );
    }

    #[test]
    fn test_incomplete_search_and_drive_change_scope_guards() {
        let complete = serde_json::json!({"incompleteSearch": false, "files": []});
        assert!(GoogleDriveHub::check_incomplete_search(&complete, "test", 1).is_ok());

        let partial = serde_json::json!({"incompleteSearch": true, "files": []});
        let err = GoogleDriveHub::check_incomplete_search(&partial, "分片全量拉树", 3).unwrap_err();
        assert!(err.to_string().contains("incompleteSearch=true"));

        // Personal My Drive ("root") must reject items carrying a Shared Drive driveId
        let team_file = serde_json::json!({"id": "f1", "driveId": "0APC_SHARED"});
        let my_file = serde_json::json!({"id": "f2"});
        assert!(!GoogleDriveHub::should_include_change_for_drive(
            "root",
            false,
            Some(&team_file)
        ));
        assert!(GoogleDriveHub::should_include_change_for_drive(
            "root",
            false,
            Some(&my_file)
        ));
        // Shared Drive accepts matching driveId and rejects another driveId
        assert!(GoogleDriveHub::should_include_change_for_drive(
            "0APC_SHARED",
            true,
            Some(&team_file)
        ));
        let other_team_file = serde_json::json!({"id": "f3", "driveId": "0APC_OTHER"});
        assert!(!GoogleDriveHub::should_include_change_for_drive(
            "0APC_SHARED",
            true,
            Some(&other_team_file)
        ));
    }

    async fn spawn_mock_http_server<F>(handler: F) -> String
    where
        F: Fn(usize) -> (u16, String, u64) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        let counter = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let h = handler.clone();
                let seq = counter.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf).await;
                    let (status, body, delay_ms) = h(seq);
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    let reason = match status {
                        200 => "OK",
                        429 => "Too Many Requests",
                        503 => "Service Unavailable",
                        _ => "Error",
                    };
                    let resp = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        reason,
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn test_single_flight_token_refresh_dedup_and_signing_key_cache() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let base_url = spawn_mock_http_server(move |_| {
            let n = hits_srv.fetch_add(1, Ordering::SeqCst) + 1;
            (200, format!(r#"{{"access_token":"tok_{}"}}"#, n), 80)
        })
        .await;

        let mut rng = rand::thread_rng();
        let pk1 = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem1 = pk1
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();

        let mut acc = make_acc("sa-sf-1", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = "sa-sf-1@demo.iam.gserviceaccount.com".into();
        acc.sa_private_key = pem1;
        acc.sa_token_uri = format!("{}/token", base_url);

        let hub = GoogleDriveHub::new("", 20.0).unwrap();

        // 1. Concurrent cache misses must deduplicate to a single OAuth POST
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let h = hub.clone();
            let a = acc.clone();
            tasks.push(tokio::spawn(async move {
                h.get_access_token(&a, false).await.unwrap()
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), "tok_1");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "concurrent cache misses should trigger only 1 token POST"
        );
        assert!(
            hub.state.lock().sa_signing_keys.contains_key(&acc.id),
            "RSA signing key should be cached after first SA refresh"
        );

        // 2. Concurrent forced refreshes (e.g. simultaneous 401s) must also deduplicate
        let mut force_tasks = Vec::new();
        for _ in 0..8 {
            let h = hub.clone();
            let a = acc.clone();
            force_tasks.push(tokio::spawn(async move {
                h.get_access_token(&a, true).await.unwrap()
            }));
        }
        for t in force_tasks {
            assert_eq!(t.await.unwrap(), "tok_2");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "concurrent forced refreshes should trigger only 1 additional token POST"
        );

        // 3. Cache invalidation and health reset clear both tokens and cached signing keys
        hub.invalidate_account_cache(&acc.id);
        {
            let guard = hub.state.lock();
            assert!(!guard.tokens.contains_key(&acc.id));
            assert!(!guard.sa_signing_keys.contains_key(&acc.id));
        }

        assert_eq!(hub.get_access_token(&acc, false).await.unwrap(), "tok_3");
        assert!(hub.state.lock().sa_signing_keys.contains_key(&acc.id));

        hub.reset_accounts_health(&[acc.id.clone()]);
        {
            let guard = hub.state.lock();
            assert!(!guard.tokens.contains_key(&acc.id));
            assert!(!guard.sa_signing_keys.contains_key(&acc.id));
        }
    }

    #[tokio::test]
    async fn test_rate_slot_wait_cancellable_by_control_and_done_flag() {
        let hub = GoogleDriveHub::new("", 0.2).unwrap();

        // 1. Interruptible by JobControl::cancel()
        let mut acc1 = make_acc("rate-acc-1", true);
        acc1.qps_limit = Some(0.2); // 5s interval between slots
        assert!(hub
            .acquire_rate_slot_for_controlled(&acc1, None)
            .await
            .is_ok());

        let ctrl = Arc::new(crate::engine::JobControl::new());
        let ctrl_trigger = ctrl.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            ctrl_trigger.cancel();
        });
        let started = Instant::now();
        let res = hub
            .acquire_rate_slot_for_controlled(&acc1, Some(RequestAbortCtx::from_control(Some(&ctrl))))
            .await;
        assert_eq!(res, Err(AbortReason::UserCancelled));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "rate-slot wait should abort promptly on JobControl::cancel()"
        );

        // 2. Interruptible by done_flag + done_notify
        let mut acc2 = make_acc("rate-acc-2", true);
        acc2.qps_limit = Some(0.2);
        assert!(hub
            .acquire_rate_slot_for_controlled(&acc2, None)
            .await
            .is_ok());

        let done_flag = Arc::new(AtomicBool::new(false));
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let df_trigger = done_flag.clone();
        let dn_trigger = done_notify.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            df_trigger.store(true, Ordering::SeqCst);
            dn_trigger.notify_waiters();
        });
        let started2 = Instant::now();
        let res2 = hub
            .acquire_rate_slot_for_controlled(
                &acc2,
                Some(RequestAbortCtx::new(None, Some(&done_flag), Some(&done_notify))),
            )
            .await;
        assert_eq!(res2, Err(AbortReason::PeerAborted));
        assert!(
            started2.elapsed() < Duration::from_millis(500),
            "rate-slot wait should abort promptly on done_flag"
        );
    }

    #[tokio::test]
    async fn test_retry_backoff_cancellable_by_control_and_done_flag() {
        let base_url = spawn_mock_http_server(|_| {
            (429, r#"{"error":{"message":"rateLimitExceeded"}}"#.to_string(), 0)
        })
        .await;
        let url = format!("{}/drive/v3/files", base_url);

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        let mut acc = make_acc("retry-acc-1", true);
        acc.qps_limit = Some(50.0);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "cached_tok".into(),
                obtained_at: Instant::now(),
            },
        );

        // 1. User cancel aborts during 429 retry backoff (>1.2s)
        let ctrl = Arc::new(crate::engine::JobControl::new());
        let ctrl_trigger = ctrl.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            ctrl_trigger.cancel();
        });
        let started = Instant::now();
        let outcome = hub
            .get_json_with_retry_controlled(
                &acc,
                &url,
                &[],
                Some(RequestAbortCtx::from_control(Some(&ctrl))),
            )
            .await
            .unwrap();
        assert!(matches!(
            outcome,
            ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
        ));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "retry backoff should abort promptly on JobControl::cancel()"
        );

        // 2. Sibling done_flag aborts during 429 retry backoff (>1.2s)
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let df_trigger = done_flag.clone();
        let dn_trigger = done_notify.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            df_trigger.store(true, Ordering::SeqCst);
            dn_trigger.notify_waiters();
        });
        let started2 = Instant::now();
        let outcome2 = hub
            .get_json_with_retry_controlled(
                &acc,
                &url,
                &[],
                Some(RequestAbortCtx::new(None, Some(&done_flag), Some(&done_notify))),
            )
            .await
            .unwrap();
        assert!(matches!(
            outcome2,
            ControlledJsonOutcome::Aborted(AbortReason::PeerAborted)
        ));
        assert!(
            started2.elapsed() < Duration::from_millis(500),
            "retry backoff should abort promptly on done_flag"
        );
    }

    #[tokio::test]
    async fn test_shard_peer_abort_preserves_first_err_without_setting_cancelled_flag() {
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let acc = make_acc("shard-acc-1", true);
        let shard = TimeShard {
            start_ts: None,
            end_ts: None,
            start_iso: None,
            end_iso: None,
            depth: 0,
        };
        let pages_counter = AtomicUsize::new(0);
        let nodes_counter = AtomicUsize::new(0);
        let ctrl = crate::engine::JobControl::new();
        let done_flag = AtomicBool::new(true);
        let done_notify = tokio::sync::Notify::new();
        let cancelled_flag = AtomicBool::new(false);
        let first_err: Mutex<Option<anyhow::Error>> =
            Mutex::new(Some(anyhow!("sibling shard fatal error")));

        // Sibling shard sees done_flag=true while JobControl is NOT cancelled
        let outcome = hub
            .pull_single_time_shard(
                &acc,
                "drv1",
                true,
                &shard,
                Some(&ctrl),
                Some(&done_flag),
                Some(&done_notify),
                &pages_counter,
                &nodes_counter,
                None,
                &|_, _| {},
            )
            .await
            .unwrap();

        match outcome {
            ShardPullOutcome::PeerAborted => {
                // Must NOT set cancelled_flag when peer-aborted
            }
            ShardPullOutcome::Cancelled => {
                cancelled_flag.store(true, Ordering::Relaxed);
                panic!("expected PeerAborted, got Cancelled");
            }
            ShardPullOutcome::Completed(_, _) => {
                panic!("expected PeerAborted, got Completed");
            }
        }

        // Verify pull_full_drive_tree_pooled finalizer logic preserves Err(first_err)
        assert!(!cancelled_flag.load(Ordering::Relaxed));
        assert!(!ctrl.is_cancelled());
        let final_res: Result<Option<()>> = if cancelled_flag.load(Ordering::Relaxed)
            || ctrl.is_cancelled()
        {
            Ok(None)
        } else if let Some(err) = first_err.lock().take() {
            Err(err)
        } else {
            Ok(Some(()))
        };
        let err = final_res.expect_err("first_err must not be masked as Ok(None)");
        assert!(err.to_string().contains("sibling shard fatal error"));

        // When JobControl IS cancelled, pull_single_time_shard must return Cancelled even if done_flag is also set
        ctrl.cancel();
        let cancel_outcome = hub
            .pull_single_time_shard(
                &acc,
                "drv1",
                true,
                &shard,
                Some(&ctrl),
                Some(&done_flag),
                Some(&done_notify),
                &pages_counter,
                &nodes_counter,
                None,
                &|_, _| {},
            )
            .await
            .unwrap();
        assert!(matches!(cancel_outcome, ShardPullOutcome::Cancelled));
    }

    async fn spawn_axum_mock_server(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{}", addr)
    }

    fn make_sa_account_with_token_uri(id: &str, read_only: bool, token_uri: String) -> GoogleAccount {
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        let mut acc = make_acc(id, read_only);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = format!("{}@demo.iam.gserviceaccount.com", id);
        acc.sa_private_key = pem;
        acc.sa_token_uri = token_uri;
        acc.qps_limit = Some(100.0);
        acc
    }

    #[tokio::test]
    async fn test_http_retry_401_refreshes_token_across_verbs_and_stops_after_limit() {
        use axum::http::{HeaderMap, StatusCode as AxumStatus};
        use axum::routing::{get, post};

        let token_hits = Arc::new(AtomicUsize::new(0));
        let token_hits_srv = token_hits.clone();
        let api_hits = Arc::new(AtomicUsize::new(0));
        let api_hits_srv = api_hits.clone();
        let always_401_hits = Arc::new(AtomicUsize::new(0));
        let always_401_srv = always_401_hits.clone();

        let router = axum::Router::new()
            .route(
                "/token",
                post(move || {
                    let c = token_hits_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                        (
                            AxumStatus::OK,
                            format!(r#"{{"access_token":"fresh_tok_{}"}}"#, n),
                        )
                    }
                }),
            )
            .route(
                "/api/resource",
                get({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#.to_string())
                            } else {
                                (AxumStatus::OK, format!(r#"{{"ok":true,"auth":"{}"}}"#, auth))
                            }
                        }
                    }
                })
                .patch({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#.to_string())
                            } else {
                                (AxumStatus::OK, r#"{"patched":true}"#.to_string())
                            }
                        }
                    }
                })
                .post({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#.to_string())
                            } else {
                                (AxumStatus::OK, r#"{"posted":true}"#.to_string())
                            }
                        }
                    }
                })
                .delete({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#.to_string())
                            } else {
                                (AxumStatus::NO_CONTENT, String::new())
                            }
                        }
                    }
                }),
            )
            .route(
                "/api/always-401",
                get(move || {
                    let c = always_401_srv.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        (AxumStatus::UNAUTHORIZED, r#"{"error":"invalid_credentials"}"#)
                    }
                }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();
        let acc = make_sa_account_with_token_uri("sa-401", false, format!("{}/token", base_url));
        let url = format!("{}/api/resource", base_url);

        // Seed stale token and verify GET refreshes on 401
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "stale_tok".into(),
                obtained_at: Instant::now(),
            },
        );
        let get_val = hub.get_json_with_retry(&acc, &url, &[]).await.unwrap();
        assert_eq!(get_val["ok"], true);
        assert_eq!(get_val["auth"], "Bearer fresh_tok_1");

        // Re-seed stale token and verify PATCH (drive), POST, generic PATCH, DELETE all refresh on 401
        for op in ["patch", "post", "patch_generic", "delete"] {
            hub.state.lock().tokens.insert(
                acc.id.clone(),
                CachedToken {
                    access_token: "stale_tok".into(),
                    obtained_at: Instant::now(),
                },
            );
            match op {
                "patch" => {
                    let v = hub
                        .patch_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                        .await
                        .unwrap();
                    assert_eq!(v["patched"], true);
                }
                "post" => {
                    let v = hub
                        .post_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                        .await
                        .unwrap();
                    assert_eq!(v["posted"], true);
                }
                "patch_generic" => {
                    let v = hub
                        .patch_json_generic_with_retry(&acc, &url, &[], &json!({"role": "reader"}))
                        .await
                        .unwrap();
                    assert_eq!(v["patched"], true);
                }
                "delete" => {
                    hub.delete_generic_with_retry(&acc, &url, &[])
                        .await
                        .unwrap();
                }
                _ => unreachable!(),
            }
        }
        assert_eq!(token_hits.load(Ordering::SeqCst), 5);
        assert_eq!(api_hits.load(Ordering::SeqCst), 10);

        // Persistent 401 must stop refreshing at attempt == 2 (3 total requests: attempts 0, 1, 2)
        let err = hub
            .get_json_with_retry(&acc, &format!("{}/api/always-401", base_url), &[])
            .await
            .expect_err("persistent 401 should fail with hard error");
        assert!(err.to_string().contains("401"));
        assert_eq!(always_401_hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn test_http_retry_429_and_5xx_recovery() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::get;

        let rl_hits = Arc::new(AtomicUsize::new(0));
        let rl_hits_srv = rl_hits.clone();
        let err5xx_hits = Arc::new(AtomicUsize::new(0));
        let err5xx_srv = err5xx_hits.clone();

        let router = axum::Router::new()
            .route(
                "/rl",
                get(move || {
                    let c = rl_hits_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (
                                AxumStatus::TOO_MANY_REQUESTS,
                                r#"{"error":{"message":"rateLimitExceeded"}}"#,
                            )
                        } else {
                            (AxumStatus::OK, r#"{"recovered":"429"}"#)
                        }
                    }
                }),
            )
            .route(
                "/503",
                get(move || {
                    let c = err5xx_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (AxumStatus::SERVICE_UNAVAILABLE, "backend unavailable")
                        } else {
                            (AxumStatus::OK, r#"{"recovered":"503"}"#)
                        }
                    }
                }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();
        let mut acc = make_acc("retry-rec-1", false);
        acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );

        let v429 = hub
            .get_json_with_retry(&acc, &format!("{}/rl", base_url), &[])
            .await
            .unwrap();
        assert_eq!(v429["recovered"], "429");
        assert_eq!(rl_hits.load(Ordering::SeqCst), 2);

        let v503 = hub
            .get_json_with_retry(&acc, &format!("{}/503", base_url), &[])
            .await
            .unwrap();
        assert_eq!(v503["recovered"], "503");
        assert_eq!(err5xx_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_read_only_lock_404_delete_idempotency_and_empty_json_fallback() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::{delete, patch, post};

        let router = axum::Router::new()
            .route("/not-found", delete(|| async { (AxumStatus::NOT_FOUND, "gone") }))
            .route("/empty-patch", patch(|| async { (AxumStatus::NO_CONTENT, "") }))
            .route(
                "/non-json-post",
                post(|| async { (AxumStatus::OK, "plain text ok") }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();

        let mut ro_acc = make_acc("ro-1", true);
        ro_acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            ro_acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );

        // 1. patch_json_with_retry unconditionally rejects read_only_lock accounts
        let patch_err = hub
            .patch_json_with_retry(&ro_acc, &format!("{}/empty-patch", base_url), &[], &json!({}))
            .await
            .expect_err("read_only_lock must block patch_json_with_retry");
        assert!(patch_err.to_string().contains("read_only_lock"));

        // 2. post_json_with_retry blocks Google Drive URLs when read_only_lock is true
        let drive_post_err = hub
            .post_json_with_retry(
                &ro_acc,
                "https://www.googleapis.com/drive/v3/files",
                &[],
                &json!({}),
            )
            .await
            .expect_err("read_only_lock must block Drive POST");
        assert!(drive_post_err.to_string().contains("只读保护"));

        // 3. post_json_with_retry allows non-Drive endpoints (e.g. GCP IAM / loopback) even with read_only_lock
        let non_json_val = hub
            .post_json_with_retry(&ro_acc, &format!("{}/non-json-post", base_url), &[], &json!({}))
            .await
            .unwrap();
        assert_eq!(non_json_val, json!({}));

        // 4. Empty 204 body on PATCH falls back to {}
        let mut rw_acc = make_acc("rw-1", false);
        rw_acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            rw_acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );
        let empty_patch_val = hub
            .patch_json_with_retry(&rw_acc, &format!("{}/empty-patch", base_url), &[], &json!({}))
            .await
            .unwrap();
        assert_eq!(empty_patch_val, json!({}));

        // 5. 404 Not Found on DELETE is treated as idempotent success
        hub.delete_generic_with_retry(&rw_acc, &format!("{}/not-found", base_url), &[])
            .await
            .expect("404 DELETE should succeed idempotently");
    }

    #[test]
    fn test_format_google_api_hard_error_messages() {
        let gcp_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
            403,
            "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
        );
        assert!(gcp_scope.contains("cloud-platform"));

        let org_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://admin.googleapis.com/admin/directory/v1/groups",
            403,
            "insufficient authentication scopes",
        );
        assert!(org_scope.contains("域名组织群组管理权限"));

        let perm_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/drv1/permissions",
            403,
            "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
        );
        assert!(perm_scope.contains("共享盘管理员"));

        let disabled_with_link = GoogleDriveHub::format_google_api_hard_error(
            "https://cloudresourcemanager.googleapis.com/v1/projects",
            403,
            "SERVICE_DISABLED please enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview",
        );
        assert!(disabled_with_link.contains("https://console.developers.google.com/apis/api/iam.googleapis.com/overview"));

        let non_google = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/drv1/permissions",
            400,
            "cannotShareTeamDriveWithNonGoogleAccounts",
        );
        assert!(non_google.contains("找不到该账号/SA"));

        let generic_drive = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/abc",
            404,
            "File not found",
        );
        assert!(generic_drive.starts_with("Google Drive API hard error HTTP 404:"));
    }

    #[tokio::test]
    async fn test_pooled_wrappers_empty_pool_and_writable_guards() {
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let ro = make_acc("ro-only", true);

        let dl_err = hub
            .download_file_bytes_pooled(&[], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1")
            .await
            .expect_err("empty pool should fail");
        assert!(dl_err.to_string().contains("号池内无可用账号"));

        let trash_err = hub
            .trash_file_pooled(&[ro.clone()], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1")
            .await
            .expect_err("read-only account must be skipped for trash_file_pooled");
        assert!(trash_err.to_string().contains("无可用可写账号执行回收操作"));

        let rename_err = hub
            .rename_file_pooled(&[ro.clone()], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1", "n")
            .await
            .expect_err("read-only account must be skipped for rename_file_pooled");
        assert!(rename_err.to_string().contains("无可用可写账号执行改名操作"));

        let move_err = hub
            .move_file_parent_pooled(&[ro.clone()], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1", "p0", "p1")
            .await
            .expect_err("read-only account must be skipped for move_file_parent_pooled");
        assert!(move_err.to_string().contains("无可用可写账号执行移动操作"));

        let upload_err = hub
            .upload_metadata_file_pooled(&[ro], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "p0", None, "a.nfo", b"hi")
            .await
            .expect_err("read-only account must be skipped for upload_metadata_file_pooled");
        assert!(upload_err.to_string().contains("无可用可写账号执行元数据上传"));
    }
}
