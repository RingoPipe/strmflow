use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, RealtimeLogEvent};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct WatchThrottleKey {
    pub(super) coord_ptr: usize,
    pub(super) coord_started_at: Instant,
    pub(super) drive_id: String,
}

impl WatchThrottleKey {
    pub(super) fn new(coord: &SyncCoordinator, drive_id: &str) -> Self {
        Self {
            coord_ptr: Arc::as_ptr(&coord.log_ring) as usize,
            coord_started_at: coord.started_at,
            drive_id: drive_id.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::engine::watch) struct WatchDriveFingerprint {
    watch_channel_id: String,
    watch_account_id: String,
    start_page_token: String,
    public_url: String,
    gd_webhook_path: String,
    gd_webhook_secret_hash: [u8; 32],
}

impl WatchDriveFingerprint {
    pub(in crate::engine::watch) fn from_state(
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
pub(super) enum WatchThrottleKind {
    Transient {
        failures: u32,
        next_attempt_at: Instant,
    },
    Suppressed {
        retry_at: Instant,
    },
}

pub(super) struct WatchThrottleEntry {
    pub(super) owner: Weak<Mutex<VecDeque<RealtimeLogEvent>>>,
    pub(super) fingerprint: Option<WatchDriveFingerprint>,
    pub(super) kind: WatchThrottleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine::watch) enum WatchErrorClass {
    Terminal,
    Transient { retry_after: Option<Duration> },
}
