use super::policy::{compute_transient_backoff_delay, WATCH_RENEWAL_SUPPRESSION_TTL_SECS};
use super::types::{
    WatchDriveFingerprint, WatchThrottleEntry, WatchThrottleKey, WatchThrottleKind,
};
use crate::engine::SyncCoordinator;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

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

pub(in crate::engine::watch) fn is_pre_db_throttled(
    coord: &SyncCoordinator,
    drive_id: &str,
    now: Instant,
) -> bool {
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

pub(in crate::engine::watch) fn check_or_reset_throttle(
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

pub(in crate::engine::watch) fn record_transient_failure(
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

pub(in crate::engine::watch) fn record_terminal_suppression(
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

pub(in crate::engine::watch) fn clear_throttle(coord: &SyncCoordinator, drive_id: &str) {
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
