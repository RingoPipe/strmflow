use super::SyncCoordinator;
use crate::db::WatchChannelCas;
use crate::models::*;
use anyhow::{anyhow, Result};
use futures::stream::{self, StreamExt};
use parking_lot::Mutex;
use rand::Rng;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

pub const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;
pub const WATCH_RECONCILE_CONCURRENCY: usize = 4;
const WATCH_RENEWAL_BACKOFF_BASE_SECS: u64 = 30;
const WATCH_RENEWAL_BACKOFF_MAX_SECS: u64 = 3600;
const WATCH_RENEWAL_SUPPRESSION_TTL_SECS: u64 = 6 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchRenewalOutcome {
    Renewed,
    Skipped,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchReconcileReport {
    pub reregistered: usize,
    pub stopped: usize,
    pub failed: usize,
}

#[derive(Default)]
pub(super) struct WatchReconcileLoopState {
    running: bool,
    pending: bool,
}

struct WatchReconcileRunningGuard {
    state: Arc<Mutex<WatchReconcileLoopState>>,
    armed: bool,
}

impl WatchReconcileRunningGuard {
    fn new(state: Arc<Mutex<WatchReconcileLoopState>>) -> Self {
        Self { state, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WatchReconcileRunningGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut state = self.state.lock();
            state.running = false;
            state.pending = false;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchRenewalAttemptOutcome {
    Renewed,
    Skipped,
    CasConflict,
}

impl WatchRenewalAttemptOutcome {
    fn into_outcome(self) -> WatchRenewalOutcome {
        match self {
            Self::Renewed => WatchRenewalOutcome::Renewed,
            Self::Skipped | Self::CasConflict => WatchRenewalOutcome::Skipped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchRenewalMode {
    DirectExpiring,
    ScheduledExpiring,
    ForceActive,
}

impl WatchRenewalMode {
    fn enforce_throttle(self) -> bool {
        matches!(self, Self::ScheduledExpiring)
    }

    fn matches_target(self, drive: &DriveRecord, now_epoch_ms: i64) -> bool {
        match self {
            Self::ForceActive => !drive.watch_channel_id.is_empty(),
            Self::DirectExpiring | Self::ScheduledExpiring => {
                should_renew_watch_channel(drive, now_epoch_ms)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WatchThrottleKey {
    coord_ptr: usize,
    coord_started_at: Instant,
    drive_id: String,
}

impl WatchThrottleKey {
    fn new(coord: &SyncCoordinator, drive_id: &str) -> Self {
        Self {
            coord_ptr: Arc::as_ptr(&coord.log_ring) as usize,
            coord_started_at: coord.started_at,
            drive_id: drive_id.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WatchDriveFingerprint {
    watch_channel_id: String,
    watch_account_id: String,
    start_page_token: String,
    public_url: String,
    gd_webhook_path: String,
    gd_webhook_secret_hash: [u8; 32],
}

impl WatchDriveFingerprint {
    fn from_state(
        drive: &DriveRecord,
        public_url: &str,
        gd_webhook_path: &str,
        gd_webhook_secret: &str,
    ) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(gd_webhook_secret.as_bytes());
        let gd_webhook_secret_hash: [u8; 32] = hasher.finalize().into();
        Self {
            watch_channel_id: drive.watch_channel_id.clone(),
            watch_account_id: drive.effective_watch_account_id().to_string(),
            start_page_token: drive.start_page_token.clone(),
            public_url: public_url.to_string(),
            gd_webhook_path: gd_webhook_path.to_string(),
            gd_webhook_secret_hash,
        }
    }
}

#[derive(Debug, Clone)]
enum WatchThrottleKind {
    Transient {
        failures: u32,
        next_attempt_at: Instant,
    },
    Suppressed {
        retry_at: Instant,
    },
}

struct WatchThrottleEntry {
    owner: Weak<Mutex<VecDeque<RealtimeLogEvent>>>,
    fingerprint: Option<WatchDriveFingerprint>,
    kind: WatchThrottleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchErrorClass {
    Terminal,
    Transient { retry_after: Option<Duration> },
}

fn watch_throttle_registry() -> &'static Mutex<HashMap<WatchThrottleKey, WatchThrottleEntry>> {
    static REGISTRY: OnceLock<Mutex<HashMap<WatchThrottleKey, WatchThrottleEntry>>> =
        OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prune_stale_throttle_entries(map: &mut HashMap<WatchThrottleKey, WatchThrottleEntry>) {
    if !map.is_empty() {
        map.retain(|_, entry| entry.owner.strong_count() > 0);
    }
}

fn compute_transient_backoff_delay(failures: u32, retry_after: Option<Duration>) -> Duration {
    let max_delay = Duration::from_secs(WATCH_RENEWAL_BACKOFF_MAX_SECS);
    if let Some(ra) = retry_after.filter(|d| !d.is_zero()) {
        return ra.min(max_delay);
    }
    let exp = 1u64 << failures.saturating_sub(1).min(7);
    let base_secs = WATCH_RENEWAL_BACKOFF_BASE_SECS
        .saturating_mul(exp)
        .min(WATCH_RENEWAL_BACKOFF_MAX_SECS);
    let base_ms = base_secs.saturating_mul(1000);
    let max_jitter_ms = (base_ms / 4).max(1);
    let jitter_ms = rand::thread_rng().gen_range(0..=max_jitter_ms);
    Duration::from_millis(base_ms.saturating_add(jitter_ms)).min(max_delay)
}

fn is_pre_db_throttled(coord: &SyncCoordinator, drive_id: &str, now: Instant) -> bool {
    let key = WatchThrottleKey::new(coord, drive_id);
    let mut reg = watch_throttle_registry().lock();
    prune_stale_throttle_entries(&mut reg);
    match reg.get(&key) {
        Some(WatchThrottleEntry {
            fingerprint: None,
            kind: WatchThrottleKind::Transient {
                next_attempt_at, ..
            },
            ..
        }) => now < *next_attempt_at,
        _ => false,
    }
}

fn check_or_reset_throttle(
    coord: &SyncCoordinator,
    drive_id: &str,
    fingerprint: &WatchDriveFingerprint,
    now: Instant,
) -> bool {
    let key = WatchThrottleKey::new(coord, drive_id);
    let mut reg = watch_throttle_registry().lock();
    prune_stale_throttle_entries(&mut reg);
    let Some(entry) = reg.get(&key) else {
        return false;
    };
    if entry.fingerprint.as_ref() != Some(fingerprint) {
        reg.remove(&key);
        return false;
    }
    match entry.kind {
        WatchThrottleKind::Suppressed { retry_at } => {
            if now < retry_at {
                true
            } else {
                reg.remove(&key);
                false
            }
        }
        WatchThrottleKind::Transient {
            next_attempt_at, ..
        } => now < next_attempt_at,
    }
}

fn record_transient_failure(
    coord: &SyncCoordinator,
    drive_id: &str,
    fingerprint: Option<WatchDriveFingerprint>,
    retry_after: Option<Duration>,
    now: Instant,
) -> Duration {
    let key = WatchThrottleKey::new(coord, drive_id);
    let mut reg = watch_throttle_registry().lock();
    prune_stale_throttle_entries(&mut reg);
    let failures = match reg.get(&key) {
        Some(WatchThrottleEntry {
            fingerprint: existing_fp,
            kind: WatchThrottleKind::Transient { failures, .. },
            ..
        }) if *existing_fp == fingerprint => failures.saturating_add(1),
        _ => 1,
    };
    let delay = compute_transient_backoff_delay(failures, retry_after);
    reg.insert(
        key,
        WatchThrottleEntry {
            owner: Arc::downgrade(&coord.log_ring),
            fingerprint,
            kind: WatchThrottleKind::Transient {
                failures,
                next_attempt_at: now + delay,
            },
        },
    );
    delay
}

fn record_terminal_suppression(
    coord: &SyncCoordinator,
    drive_id: &str,
    fingerprint: WatchDriveFingerprint,
    now: Instant,
) -> Duration {
    let ttl = Duration::from_secs(WATCH_RENEWAL_SUPPRESSION_TTL_SECS);
    let key = WatchThrottleKey::new(coord, drive_id);
    let mut reg = watch_throttle_registry().lock();
    prune_stale_throttle_entries(&mut reg);
    reg.insert(
        key,
        WatchThrottleEntry {
            owner: Arc::downgrade(&coord.log_ring),
            fingerprint: Some(fingerprint),
            kind: WatchThrottleKind::Suppressed {
                retry_at: now + ttl,
            },
        },
    );
    ttl
}

fn clear_throttle(coord: &SyncCoordinator, drive_id: &str) {
    let key = WatchThrottleKey::new(coord, drive_id);
    let mut reg = watch_throttle_registry().lock();
    reg.remove(&key);
}

pub fn clear_watch_renewal_throttle(coord: &SyncCoordinator, drive_id: &str) {
    clear_throttle(coord, drive_id);
}

pub fn prune_watch_renewal_throttles<'a>(
    coord: &SyncCoordinator,
    active_drive_ids: impl IntoIterator<Item = &'a str>,
) {
    let active: HashSet<&str> = active_drive_ids.into_iter().collect();
    let coord_ptr = Arc::as_ptr(&coord.log_ring) as usize;
    let coord_started_at = coord.started_at;
    let mut reg = watch_throttle_registry().lock();
    reg.retain(|key, entry| {
        if entry.owner.strong_count() == 0 {
            return false;
        }
        if key.coord_ptr == coord_ptr && key.coord_started_at == coord_started_at {
            return active.contains(key.drive_id.as_str());
        }
        true
    });
}

fn classify_register_watch_error(err: &anyhow::Error) -> WatchErrorClass {
    match crate::gdrive::watch_register_http_error(err) {
        Some((401, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((403, true, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((429 | 503, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((400 | 403 | 404, false, _)) => WatchErrorClass::Terminal,
        _ => WatchErrorClass::Transient { retry_after: None },
    }
}

async fn stop_watch_channel_interruptible(
    coord: &SyncCoordinator,
    acc: &GoogleAccount,
    channel_id: &str,
    resource_id: &str,
) -> Option<Result<()>> {
    if channel_id.is_empty() || resource_id.is_empty() {
        return Some(Ok(()));
    }
    let mut shutdown_rx = coord.shutdown_rx();
    let gdrive_drive = coord.gdrive.drive();
    tokio::select! {
        biased;
        _ = super::wait_for_shutdown(&mut shutdown_rx) => None,
        res = gdrive_drive.stop_watch_channel(acc, channel_id, resource_id) => Some(res),
    }
}

fn record_register_watch_failure(
    coord: &SyncCoordinator,
    fresh_drive: &DriveRecord,
    fingerprint: WatchDriveFingerprint,
    err: &anyhow::Error,
    enforce_throttle: bool,
) {
    if enforce_throttle {
        match classify_register_watch_error(err) {
            WatchErrorClass::Terminal => {
                let ttl = record_terminal_suppression(
                    coord,
                    &fresh_drive.drive_id,
                    fingerprint,
                    Instant::now(),
                );
                tracing::error!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = ttl.as_secs(),
                    error = %err,
                    "Failed to register renewed Google Drive watch channel; suppressing retries until config changes or ceiling expires"
                );
            }
            WatchErrorClass::Transient { retry_after } => {
                let delay = record_transient_failure(
                    coord,
                    &fresh_drive.drive_id,
                    Some(fingerprint),
                    retry_after,
                    Instant::now(),
                );
                tracing::error!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to register renewed Google Drive watch channel; backing off before retry"
                );
            }
        }
    } else {
        tracing::error!(
            drive_id = %fresh_drive.drive_id,
            error = %err,
            "Failed to register renewed Google Drive watch channel"
        );
    }
    crate::metrics::record_watch_renewal("error");
    coord.emit_log(
        "ERROR",
        "WatchRenew",
        format!(
            "网盘 '{}' Webhook 通道续期注册失败: {}",
            fresh_drive.drive_name, err
        ),
    );
}

enum LoadedWatchTarget {
    Found(Box<(DriveRecord, GoogleAccount)>),
    MissingDrive,
    MissingAccount {
        drive: Box<DriveRecord>,
        account_id: String,
    },
}

pub fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
}

async fn try_renew_drive_watch_channel_inner(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
    mode: WatchRenewalMode,
) -> Result<WatchRenewalAttemptOutcome> {
    let enforce_throttle = mode.enforce_throttle();
    if coord.is_shutting_down()
        || (enforce_throttle && is_pre_db_throttled(coord, drive_id, Instant::now()))
    {
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    }

    // Reload fresh drive state right before renewing so we use the latest
    // start_page_token and abort if the watch channel was stopped or
    // already renewed by an API call.
    let drive_id_owned = drive_id.to_string();
    let loaded = match coord
        .db
        .run_blocking(move |db| {
            let Some(fresh_drive) = db.get_drive(&drive_id_owned)? else {
                return Ok(LoadedWatchTarget::MissingDrive);
            };
            let watch_acc_id = fresh_drive.effective_watch_account_id().to_string();
            let Some(acc) = db.get_account(&watch_acc_id)? else {
                return Ok(LoadedWatchTarget::MissingAccount {
                    drive: Box::new(fresh_drive),
                    account_id: watch_acc_id,
                });
            };
            Ok(LoadedWatchTarget::Found(Box::new((fresh_drive, acc))))
        })
        .await
    {
        Ok(target) => target,
        Err(err) => {
            if enforce_throttle {
                let delay = record_transient_failure(coord, drive_id, None, None, Instant::now());
                tracing::error!(
                    drive_id = %drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to load drive/account state for watch channel renewal"
                );
            } else {
                tracing::error!(
                    drive_id = %drive_id,
                    error = %err,
                    "Failed to load drive/account state for watch channel renewal"
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("读取网盘 '{}' Webhook 续期状态失败: {}", drive_id, err),
            );
            return Err(err);
        }
    };

    let fresh_now_ms = chrono::Utc::now().timestamp() * 1000;
    let (fresh_drive, acc) = match loaded {
        LoadedWatchTarget::Found(pair) => *pair,
        LoadedWatchTarget::MissingDrive => {
            clear_throttle(coord, drive_id);
            tracing::warn!(
                drive_id = %drive_id,
                "Watch channel renewal aborted: drive record not found"
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("网盘 '{}' 不存在，无法续期 Webhook 通道", drive_id),
            );
            return Err(anyhow!("网盘 '{}' 不存在", drive_id));
        }
        LoadedWatchTarget::MissingAccount { drive, account_id } => {
            if !mode.matches_target(&drive, fresh_now_ms) {
                clear_throttle(coord, drive_id);
                return Ok(WatchRenewalAttemptOutcome::Skipped);
            }
            let fingerprint = WatchDriveFingerprint::from_state(
                &drive,
                public_url,
                gd_webhook_path,
                gd_webhook_secret,
            );
            if enforce_throttle
                && check_or_reset_throttle(coord, drive_id, &fingerprint, Instant::now())
            {
                return Ok(WatchRenewalAttemptOutcome::Skipped);
            }
            if enforce_throttle {
                let ttl = record_terminal_suppression(coord, drive_id, fingerprint, Instant::now());
                tracing::warn!(
                    drive_id = %drive_id,
                    account_id = %account_id,
                    retry_after_secs = ttl.as_secs(),
                    "Watch channel renewal aborted: watch account record not found; suppressing retries until config changes or ceiling expires"
                );
            } else {
                tracing::warn!(
                    drive_id = %drive_id,
                    account_id = %account_id,
                    "Watch channel renewal aborted: watch account record not found"
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' 绑定的 Watch 账号 '{}' 不存在，无法续期 Webhook 通道",
                    drive.drive_name, account_id
                ),
            );
            return Err(anyhow!(
                "网盘 '{}' 绑定的 Watch 账号 '{}' 不存在",
                drive_id,
                account_id
            ));
        }
    };

    if !mode.matches_target(&fresh_drive, fresh_now_ms) {
        clear_throttle(coord, drive_id);
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    }
    let fingerprint = WatchDriveFingerprint::from_state(
        &fresh_drive,
        public_url,
        gd_webhook_path,
        gd_webhook_secret,
    );
    if enforce_throttle && check_or_reset_throttle(coord, drive_id, &fingerprint, Instant::now()) {
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    }
    if fresh_drive.start_page_token.trim().is_empty() {
        if enforce_throttle {
            let ttl = record_terminal_suppression(coord, drive_id, fingerprint, Instant::now());
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                retry_after_secs = ttl.as_secs(),
                "Watch channel renewal aborted: start_page_token is empty; suppressing retries until config changes or ceiling expires"
            );
        } else {
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                "Watch channel renewal aborted: start_page_token is empty"
            );
        }
        crate::metrics::record_watch_renewal("error");
        coord.emit_log(
            "ERROR",
            "WatchRenew",
            format!(
                "网盘 '{}' 缺少有效变更游标 (start_page_token)，无法续期 Webhook 通道",
                fresh_drive.drive_name
            ),
        );
        return Err(anyhow!(
            "网盘 '{}' 缺少有效变更游标 (start_page_token)",
            fresh_drive.drive_id
        ));
    }

    let old_channel_id = fresh_drive.watch_channel_id.clone();
    let old_resource_id = fresh_drive.watch_resource_id.clone();
    let expected_watch_account_id = fresh_drive.effective_watch_account_id().to_string();
    let cb = format!(
        "{}/{}",
        public_url.trim_end_matches('/'),
        gd_webhook_path.trim_start_matches('/')
    );
    // Register and persist the replacement channel BEFORE stopping the old one
    // so transient network/API errors never leave the drive without an active Push channel.
    let mut shutdown_rx = coord.shutdown_rx();
    let reg = tokio::select! {
        biased;
        _ = super::wait_for_shutdown(&mut shutdown_rx) => {
            tracing::info!(
                drive_id = %fresh_drive.drive_id,
                "Watch channel renewal cancelled due to coordinator shutdown"
            );
            return Ok(WatchRenewalAttemptOutcome::Skipped);
        }
        res = async {
            if enforce_throttle {
                coord
                    .gdrive
                    .drive().register_watch_channel_for_scheduler(
                        &acc,
                        &fresh_drive.drive_id,
                        fresh_drive.is_team_drive,
                        &fresh_drive.start_page_token,
                        &cb,
                        gd_webhook_secret,
                    )
                    .await
            } else {
                coord
                    .gdrive
                    .drive().register_watch_channel(
                        &acc,
                        &fresh_drive.drive_id,
                        fresh_drive.is_team_drive,
                        &fresh_drive.start_page_token,
                        &cb,
                        gd_webhook_secret,
                    )
                    .await
            }
        } => match res {
            Ok(reg) => reg,
            Err(err) => {
                record_register_watch_failure(
                    coord,
                    &fresh_drive,
                    fingerprint,
                    &err,
                    enforce_throttle,
                );
                return Err(err);
            }
        }
    };

    match coord
        .db
        .compare_and_swap_watch_channel(WatchChannelCas {
            drive_id: fresh_drive.drive_id.clone(),
            expected_channel_id: old_channel_id.clone(),
            expected_resource_id: old_resource_id.clone(),
            expected_watch_account_id,
            new_channel_id: reg.channel_id.clone(),
            new_resource_id: reg.resource_id.clone(),
            new_expiration: Some(reg.expiration_ms),
        })
        .await
    {
        Ok(true) => {
            clear_throttle(coord, drive_id);
        }
        Ok(false) => {
            clear_throttle(coord, drive_id);
            tracing::info!(
                drive_id = %fresh_drive.drive_id,
                new_channel_id = %reg.channel_id,
                "Watch renewal skipped after concurrent state change; stopping orphaned channel"
            );
            if let Some(Err(stop_err)) =
                stop_watch_channel_interruptible(coord, &acc, &reg.channel_id, &reg.resource_id)
                    .await
            {
                tracing::warn!(
                    "Failed to stop orphaned renewed watch channel {} for drive {}: {}",
                    reg.channel_id,
                    fresh_drive.drive_id,
                    stop_err
                );
                coord.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "网盘 '{}' 清理并发冲突的 Webhook 续期通道失败: {}",
                        fresh_drive.drive_name, stop_err
                    ),
                );
            }
            return Ok(WatchRenewalAttemptOutcome::CasConflict);
        }
        Err(err) => {
            if enforce_throttle {
                let delay = record_transient_failure(
                    coord,
                    drive_id,
                    Some(fingerprint),
                    None,
                    Instant::now(),
                );
                tracing::warn!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to persist renewed watch channel for drive {}: {}",
                    fresh_drive.drive_id,
                    err
                );
            } else {
                tracing::warn!(
                    drive_id = %fresh_drive.drive_id,
                    error = %err,
                    "Failed to persist renewed watch channel for drive {}: {}",
                    fresh_drive.drive_id,
                    err
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' Webhook 续期通道写入数据库失败: {}",
                    fresh_drive.drive_name, err
                ),
            );
            if let Some(Err(stop_err)) =
                stop_watch_channel_interruptible(coord, &acc, &reg.channel_id, &reg.resource_id)
                    .await
            {
                tracing::warn!(
                    "Failed to stop leaked renewed watch channel {} for drive {}: {}",
                    reg.channel_id,
                    fresh_drive.drive_id,
                    stop_err
                );
                coord.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "网盘 '{}' 回滚清理泄漏的 Webhook 通道失败: {}",
                        fresh_drive.drive_name, stop_err
                    ),
                );
            }
            return Err(err);
        }
    }

    if !old_channel_id.is_empty() && !old_resource_id.is_empty() && old_channel_id != reg.channel_id
    {
        if let Some(Err(stop_err)) =
            stop_watch_channel_interruptible(coord, &acc, &old_channel_id, &old_resource_id).await
        {
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                old_channel_id = %old_channel_id,
                error = %stop_err,
                "Failed to stop replaced watch channel after renewal"
            );
            coord.emit_log(
                "WARN",
                "WatchRenew",
                format!(
                    "网盘 '{}' 旧 Webhook 通道清理失败（新通道已生效）: {}",
                    fresh_drive.drive_name, stop_err
                ),
            );
        }
    }

    crate::metrics::record_watch_renewal("renewed");
    let success_msg = match mode {
        WatchRenewalMode::ForceActive => {
            format!(
                "Webhook 配置变更，网盘 '{}' Watch 通道已自动重新注册",
                fresh_drive.drive_name
            )
        }
        WatchRenewalMode::DirectExpiring | WatchRenewalMode::ScheduledExpiring => {
            format!("网盘 '{}' Webhook 通道已自动续期", fresh_drive.drive_name)
        }
    };
    coord.emit_log("SUCCESS", "WatchRenew", success_msg);
    Ok(WatchRenewalAttemptOutcome::Renewed)
}

async fn try_reconcile_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    for attempt in 0..2 {
        if coord.is_shutting_down() {
            return Ok(WatchRenewalOutcome::Skipped);
        }
        match try_renew_drive_watch_channel_inner(
            coord,
            drive_id,
            public_url,
            gd_webhook_path,
            gd_webhook_secret,
            WatchRenewalMode::ForceActive,
        )
        .await?
        {
            WatchRenewalAttemptOutcome::Renewed => return Ok(WatchRenewalOutcome::Renewed),
            WatchRenewalAttemptOutcome::Skipped => return Ok(WatchRenewalOutcome::Skipped),
            WatchRenewalAttemptOutcome::CasConflict => {
                if attempt == 0 && !coord.is_shutting_down() {
                    let still_active = coord
                        .db
                        .get_drive(drive_id)
                        .await?
                        .is_some_and(|d| !d.watch_channel_id.is_empty());
                    if still_active {
                        tracing::info!(
                            drive_id = %drive_id,
                            "Retrying forced watch reconciliation once after concurrent channel update"
                        );
                        continue;
                    }
                }
                return Ok(WatchRenewalOutcome::Skipped);
            }
        }
    }
    Ok(WatchRenewalOutcome::Skipped)
}

/// Attempts a direct, unthrottled renewal of a single drive's Google Drive Watch channel if it is
/// within the 24-hour renewal window, returning a structured `Result<WatchRenewalOutcome>` while
/// logging all failure causes and updating `strmflow_watch_renewals_total`.
pub async fn try_renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    try_renew_drive_watch_channel_inner(
        coord,
        drive_id,
        public_url,
        gd_webhook_path,
        gd_webhook_secret,
        WatchRenewalMode::DirectExpiring,
    )
    .await
    .map(WatchRenewalAttemptOutcome::into_outcome)
}

/// Attempts a scheduled renewal of a single drive's Google Drive Watch channel with per-drive
/// exponential backoff on transient faults and bounded suppression on terminal faults.
pub async fn try_renew_drive_watch_channel_scheduled(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    try_renew_drive_watch_channel_inner(
        coord,
        drive_id,
        public_url,
        gd_webhook_path,
        gd_webhook_secret,
        WatchRenewalMode::ScheduledExpiring,
    )
    .await
    .map(WatchRenewalAttemptOutcome::into_outcome)
}

/// Renews a single drive's Google Drive Watch channel directly (without scheduled backoff) if it
/// is within the 24-hour renewal window. Registers and persists the replacement channel BEFORE
/// stopping the old one so transient network/API errors never leave the drive without an active
/// Push channel. Returns `true` if the channel was renewed, `false` if skipped or failed.
pub async fn renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> bool {
    matches!(
        try_renew_drive_watch_channel(
            coord,
            drive_id,
            public_url,
            gd_webhook_path,
            gd_webhook_secret
        )
        .await,
        Ok(WatchRenewalOutcome::Renewed)
    )
}

/// Renews a single drive's Google Drive Watch channel for scheduled background ticks, applying
/// per-drive backoff and bounded terminal fault suppression.
pub async fn renew_drive_watch_channel_scheduled(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> bool {
    matches!(
        try_renew_drive_watch_channel_scheduled(
            coord,
            drive_id,
            public_url,
            gd_webhook_path,
            gd_webhook_secret
        )
        .await,
        Ok(WatchRenewalOutcome::Renewed)
    )
}

/// Runs a single synchronous pass over all drives to renew any watch channel within 24h of expiry.
/// Returns the number of channels renewed.
pub async fn renew_expiring_watch_channels(coord: &SyncCoordinator) -> usize {
    if coord.is_shutting_down() {
        return 0;
    }
    let cfg = match coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                component = "watch_renew",
                kind = "load_config",
                error = %err,
                "Watch channel renewal pass failed to load config"
            );
            crate::metrics::record_background_error("watch_renew", "load_config");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("Webhook 自动续期加载配置失败: {}", err),
            );
            return 0;
        }
    };
    if !cfg.server.public_url.starts_with("https://") {
        return 0;
    }
    let drives = match coord.db.list_drives().await {
        Ok(drives) => drives,
        Err(err) => {
            tracing::error!(
                component = "watch_renew",
                kind = "list_drives",
                error = %err,
                "Watch channel renewal pass failed to list drives"
            );
            crate::metrics::record_background_error("watch_renew", "list_drives");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("Webhook 自动续期读取网盘列表失败: {}", err),
            );
            return 0;
        }
    };
    prune_watch_renewal_throttles(
        coord,
        drives
            .iter()
            .filter(|d| !d.watch_channel_id.is_empty())
            .map(|d| d.drive_id.as_str()),
    );
    let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;
    let mut renewed = 0usize;
    for d in drives {
        if coord.is_shutting_down() {
            break;
        }
        if should_renew_watch_channel(&d, now_epoch_ms)
            && renew_drive_watch_channel_scheduled(
                coord,
                &d.drive_id,
                &cfg.server.public_url,
                &cfg.server.gd_webhook_path,
                &cfg.server.gd_webhook_secret,
            )
            .await
        {
            renewed += 1;
        }
    }
    renewed
}

async fn stop_drive_watch_channel_for_reconcile(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<bool> {
    if coord.is_shutting_down() {
        return Ok(false);
    }
    let drive_id_owned = drive_id.to_string();
    let cleared_opt = coord
        .db
        .run_blocking_write(move |db| {
            let live_cfg = db.load_config()?;
            if live_cfg.server.public_url.trim().starts_with("https://") {
                return Ok(None);
            }
            let Some(outcome) = db.clear_drive_watch_channel(&drive_id_owned)? else {
                return Ok(None);
            };
            let acc = outcome
                .cleared_watch
                .as_ref()
                .and_then(|c| db.get_account(&c.account_id).ok().flatten());
            Ok(Some((outcome.drive, outcome.cleared_watch, acc)))
        })
        .await?;

    let Some((drive, cleared_watch, acc_opt)) = cleared_opt else {
        return Ok(false);
    };
    clear_throttle(coord, drive_id);
    let Some(cleared) = cleared_watch else {
        return Ok(false);
    };
    if let Some(acc) = acc_opt {
        if let Some(Err(stop_err)) =
            stop_watch_channel_interruptible(coord, &acc, &cleared.channel_id, &cleared.resource_id)
                .await
        {
            tracing::warn!(
                drive_id = %drive.drive_id,
                channel_id = %cleared.channel_id,
                error = %stop_err,
                "Failed to stop Google Drive watch channel while clearing inactive webhook config"
            );
            coord.emit_log(
                "WARN",
                "WatchRenew",
                format!(
                    "公网 HTTPS 域名已失效，网盘 '{}' 本地 Watch 状态已清除，但停止旧通道失败: {}",
                    drive.drive_name, stop_err
                ),
            );
        }
    }
    coord.emit_log(
        "INFO",
        "WatchRenew",
        format!(
            "公网 HTTPS 域名已清空或改为非 HTTPS，已自动停止网盘 '{}' 的 Watch 通道",
            drive.drive_name
        ),
    );
    Ok(true)
}

/// Reconciles all drives with active watch channels after webhook configuration changes.
/// When `server.public_url` starts with `https://`, re-registers active channels using the
/// register-before-stop CAS path; otherwise stops active channels and clears stored metadata.
pub async fn reconcile_active_watch_channels(coord: &SyncCoordinator) -> WatchReconcileReport {
    let mut report = WatchReconcileReport::default();
    if coord.is_shutting_down() {
        return report;
    }
    let cfg = match coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                component = "watch_reconcile",
                kind = "load_config",
                error = %err,
                "Watch channel reconciliation failed to load config"
            );
            crate::metrics::record_background_error("watch_reconcile", "load_config");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "Webhook 配置变更后同步 Watch 通道失败（加载配置异常）: {}",
                    err
                ),
            );
            return report;
        }
    };
    let drives = match coord.db.list_drives().await {
        Ok(drives) => drives,
        Err(err) => {
            tracing::error!(
                component = "watch_reconcile",
                kind = "list_drives",
                error = %err,
                "Watch channel reconciliation failed to list drives"
            );
            crate::metrics::record_background_error("watch_reconcile", "list_drives");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "Webhook 配置变更后同步 Watch 通道失败（读取网盘列表异常）: {}",
                    err
                ),
            );
            return report;
        }
    };

    let public_url = cfg.server.public_url.trim().to_string();
    let gd_webhook_path = cfg.server.gd_webhook_path.clone();
    let gd_webhook_secret = cfg.server.gd_webhook_secret.clone();

    if public_url.starts_with("https://") {
        let active_drive_ids: Vec<String> = drives
            .into_iter()
            .filter(|d| !d.watch_channel_id.is_empty())
            .map(|d| d.drive_id)
            .collect();
        if active_drive_ids.is_empty() {
            return report;
        }
        let outcomes = stream::iter(active_drive_ids)
            .map(|drive_id| {
                let coord = coord.clone();
                let public_url = public_url.clone();
                let gd_webhook_path = gd_webhook_path.clone();
                let gd_webhook_secret = gd_webhook_secret.clone();
                async move {
                    if coord.is_shutting_down() {
                        return Ok(WatchRenewalOutcome::Skipped);
                    }
                    try_reconcile_drive_watch_channel(
                        &coord,
                        &drive_id,
                        &public_url,
                        &gd_webhook_path,
                        &gd_webhook_secret,
                    )
                    .await
                }
            })
            .buffer_unordered(WATCH_RECONCILE_CONCURRENCY)
            .collect::<Vec<_>>()
            .await;
        for outcome in outcomes {
            match outcome {
                Ok(WatchRenewalOutcome::Renewed) => report.reregistered += 1,
                Ok(WatchRenewalOutcome::Skipped) => {}
                Err(_) => report.failed += 1,
            }
        }
    } else {
        let active_drive_ids: Vec<String> = drives
            .into_iter()
            .filter(|d| !d.watch_channel_id.is_empty() || !d.watch_resource_id.is_empty())
            .map(|d| d.drive_id)
            .collect();
        if active_drive_ids.is_empty() {
            return report;
        }
        let outcomes = stream::iter(active_drive_ids)
            .map(|drive_id| {
                let coord = coord.clone();
                async move {
                    if coord.is_shutting_down() {
                        return Ok(false);
                    }
                    let res = stop_drive_watch_channel_for_reconcile(&coord, &drive_id).await;
                    if let Err(ref err) = res {
                        tracing::error!(
                            drive_id = %drive_id,
                            error = %err,
                            "Failed to stop active watch channel after public_url became non-HTTPS"
                        );
                    }
                    res
                }
            })
            .buffer_unordered(WATCH_RECONCILE_CONCURRENCY)
            .collect::<Vec<_>>()
            .await;
        for outcome in outcomes {
            match outcome {
                Ok(true) => report.stopped += 1,
                Ok(false) => {}
                Err(_) => report.failed += 1,
            }
        }
    }

    report
}

/// Schedules background watch channel reconciliation with single-flight coalescing per
/// `SyncCoordinator`. Rapid config updates never overlap and always trigger one follow-up pass
/// against the latest persisted configuration after an in-flight pass finishes.
pub fn schedule_watch_reconciliation(coord: &SyncCoordinator) -> bool {
    if coord.is_shutting_down() {
        return false;
    }
    {
        let mut state = coord.watch_reconcile_state.lock();
        if state.running {
            state.pending = true;
            return true;
        }
        state.running = true;
        state.pending = false;
    }

    let coord_bg = coord.clone();
    let spawned = coord.spawn_background_task(async move {
        let mut guard =
            WatchReconcileRunningGuard::new(Arc::clone(&coord_bg.watch_reconcile_state));
        loop {
            if coord_bg.is_shutting_down() {
                break;
            }
            let report = reconcile_active_watch_channels(&coord_bg).await;
            if report.failed > 0 {
                tracing::warn!(
                    reregistered = report.reregistered,
                    stopped = report.stopped,
                    failed = report.failed,
                    "Background watch channel reconciliation completed with failures"
                );
                coord_bg.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "Webhook 配置变更后 Watch 通道同步完成（已重注册 {}，已停止 {}，失败 {}）",
                        report.reregistered, report.stopped, report.failed
                    ),
                );
            }
            let mut state = coord_bg.watch_reconcile_state.lock();
            if state.pending && !coord_bg.is_shutting_down() {
                state.pending = false;
                continue;
            }
            state.running = false;
            state.pending = false;
            guard.disarm();
            break;
        }
    });

    if !spawned {
        let mut state = coord.watch_reconcile_state.lock();
        state.running = false;
        state.pending = false;
    }
    spawned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use tempfile::TempDir;

    fn make_test_coord() -> (TempDir, SyncCoordinator) {
        let dir = TempDir::new().expect("create temp dir");
        let db = Database::open(&dir.path().join("watch_unit.db")).expect("open db");
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).expect("create hub"),
            IntegrationDispatcher::new().expect("create dispatcher"),
        )
        .with_disk_logging_disabled();
        (dir, coord)
    }

    fn sample_drive(drive_id: &str) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            drive_name: "TestDrive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".to_string(),
            total_nodes: 10,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: "ch_1".to_string(),
            watch_resource_id: "res_1".to_string(),
            watch_expiration: None,
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
        }
    }

    #[test]
    fn test_fingerprint_includes_callback_settings_and_bounded_suppression_ttl_expires() {
        let (_dir, coord) = make_test_coord();
        let drv = sample_drive("drv_ttl");
        let fp_base = WatchDriveFingerprint::from_state(
            &drv,
            "https://a.example.com",
            "/gd-webhook",
            "secret_a",
        );
        let fp_url = WatchDriveFingerprint::from_state(
            &drv,
            "https://b.example.com",
            "/gd-webhook",
            "secret_a",
        );
        let fp_path = WatchDriveFingerprint::from_state(
            &drv,
            "https://a.example.com",
            "/gd-webhook-v2",
            "secret_a",
        );
        let fp_secret = WatchDriveFingerprint::from_state(
            &drv,
            "https://a.example.com",
            "/gd-webhook",
            "secret_b",
        );
        assert_ne!(fp_base, fp_url);
        assert_ne!(fp_base, fp_path);
        assert_ne!(fp_base, fp_secret);

        let t0 = Instant::now();
        let ttl = record_terminal_suppression(&coord, "drv_ttl", fp_base.clone(), t0);
        assert_eq!(ttl, Duration::from_secs(WATCH_RENEWAL_SUPPRESSION_TTL_SECS));

        assert!(check_or_reset_throttle(
            &coord,
            "drv_ttl",
            &fp_base,
            t0 + ttl - Duration::from_secs(1)
        ));
        assert!(!check_or_reset_throttle(
            &coord,
            "drv_ttl",
            &fp_base,
            t0 + ttl
        ));
    }

    #[test]
    fn test_prune_watch_renewal_throttles_removes_missing_drives_for_target_coordinator_only() {
        let (_dir1, coord1) = make_test_coord();
        let (_dir2, coord2) = make_test_coord();
        let t0 = Instant::now();

        let fp1 = WatchDriveFingerprint::from_state(
            &sample_drive("drv_keep"),
            "https://a.example.com",
            "/gd-webhook",
            "sec",
        );
        let fp2 = WatchDriveFingerprint::from_state(
            &sample_drive("drv_drop"),
            "https://a.example.com",
            "/gd-webhook",
            "sec",
        );
        record_terminal_suppression(&coord1, "drv_keep", fp1.clone(), t0);
        record_terminal_suppression(&coord1, "drv_drop", fp2.clone(), t0);
        record_terminal_suppression(&coord2, "drv_drop", fp2.clone(), t0);

        prune_watch_renewal_throttles(&coord1, ["drv_keep"]);

        assert!(check_or_reset_throttle(&coord1, "drv_keep", &fp1, t0));
        assert!(!check_or_reset_throttle(&coord1, "drv_drop", &fp2, t0));
        assert!(check_or_reset_throttle(&coord2, "drv_drop", &fp2, t0));
    }

    #[tokio::test]
    async fn test_stop_drive_watch_channel_for_reconcile_aborts_when_live_public_url_is_https() {
        let (_dir, coord) = make_test_coord();
        let mut cfg = coord.db.load_config().unwrap();
        cfg.server.public_url = "https://restored.example.com".to_string();
        coord.db.save_config(&cfg).await.unwrap();

        let drv = sample_drive("drv_https_restored");
        coord.db.upsert_drive(&drv).await.unwrap();

        let stopped = stop_drive_watch_channel_for_reconcile(&coord, "drv_https_restored")
            .await
            .expect("stop helper should succeed");
        assert!(
            !stopped,
            "stop helper must abort when live public_url is https://"
        );

        let persisted = coord
            .db
            .get_drive("drv_https_restored")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(persisted.watch_channel_id, "ch_1");
        assert_eq!(persisted.watch_resource_id, "res_1");
    }
}
