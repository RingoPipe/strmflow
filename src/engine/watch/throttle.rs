use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, RealtimeLogEvent};
use parking_lot::Mutex;
use rand::Rng;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

const WATCH_RENEWAL_BACKOFF_BASE_SECS: u64 = 30;
const WATCH_RENEWAL_BACKOFF_MAX_SECS: u64 = 3600;
pub(super) const WATCH_RENEWAL_SUPPRESSION_TTL_SECS: u64 = 6 * 3600;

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
pub(super) struct WatchDriveFingerprint {
    watch_channel_id: String,
    watch_account_id: String,
    start_page_token: String,
    public_url: String,
    gd_webhook_path: String,
    gd_webhook_secret_hash: [u8; 32],
}

impl WatchDriveFingerprint {
    pub(super) fn from_state(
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
pub(super) enum WatchErrorClass {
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

pub(super) fn is_pre_db_throttled(coord: &SyncCoordinator, drive_id: &str, now: Instant) -> bool {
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

pub(super) fn check_or_reset_throttle(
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

pub(super) fn record_transient_failure(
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

pub(super) fn record_terminal_suppression(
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

pub(super) fn clear_throttle(coord: &SyncCoordinator, drive_id: &str) {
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

pub(super) fn classify_register_watch_error(err: &anyhow::Error) -> WatchErrorClass {
    match crate::gdrive::watch_register_http_error(err) {
        Some((401, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((403, true, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((429 | 503, _, retry_after)) => WatchErrorClass::Transient { retry_after },
        Some((400 | 403 | 404, false, _)) => WatchErrorClass::Terminal,
        _ => WatchErrorClass::Transient { retry_after: None },
    }
}
