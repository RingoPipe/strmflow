mod calibration;
mod failover;
mod lifecycle;
mod worker;

use super::shard::TimeShard;
use super::{ShardedPullCallbacks, ShardedPullConfig};
use crate::gdrive::GoogleDriveHub;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

type ShardedProgressCb = Arc<dyn Fn(usize, usize, usize, bool) + Send + Sync>;
type CalibrationLogCb = Arc<dyn Fn(String) + Send + Sync>;

pub(in crate::gdrive) struct ShardedPullRuntime {
    hub: GoogleDriveHub,
    queue: Arc<Mutex<VecDeque<TimeShard>>>,
    active_workers: Arc<AtomicUsize>,
    target_workers: Arc<AtomicUsize>,
    calibrating_flag: Arc<AtomicBool>,
    done_flag: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
    done_notify: Arc<tokio::sync::Notify>,
    pub(in crate::gdrive) collected: Arc<Mutex<HashMap<String, CloudNode>>>,
    pages_counter: Arc<AtomicUsize>,
    nodes_counter: Arc<AtomicUsize>,
    rate_limit_counter: Arc<AtomicUsize>,
    progress_cb: ShardedProgressCb,
    log_cb: CalibrationLogCb,
    pool_accounts: Vec<GoogleAccount>,
    control: Option<Arc<crate::job_control::JobControl>>,
    first_err: Mutex<Option<anyhow::Error>>,
    cancelled_flag: AtomicBool,
    handles: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    abort_handles: Mutex<Vec<tokio::task::AbortHandle>>,
    pool_key: String,
    drive_id: String,
    is_team_drive: bool,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
    lo_hint: i64,
}

impl ShardedPullRuntime {
    pub(in crate::gdrive) fn new(
        hub: GoogleDriveHub,
        pool_accounts: Vec<GoogleAccount>,
        shards: Vec<TimeShard>,
        effective_initial: usize,
        lo_hint: i64,
        config: ShardedPullConfig,
        callbacks: ShardedPullCallbacks<ShardedProgressCb, CalibrationLogCb>,
    ) -> Self {
        // Load newest shards first so workers hit dense recent regions immediately and
        // can work-steal/bisect while sparse older shards finish in parallel.
        let queue = VecDeque::from(shards.into_iter().rev().collect::<Vec<_>>());
        Self {
            hub,
            queue: Arc::new(Mutex::new(queue)),
            active_workers: Arc::new(AtomicUsize::new(0)),
            target_workers: Arc::new(AtomicUsize::new(effective_initial)),
            calibrating_flag: Arc::new(AtomicBool::new(config.plan.calibrate)),
            done_flag: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
            done_notify: Arc::new(tokio::sync::Notify::new()),
            collected: Arc::new(Mutex::new(HashMap::new())),
            pages_counter: Arc::new(AtomicUsize::new(0)),
            nodes_counter: Arc::new(AtomicUsize::new(0)),
            rate_limit_counter: Arc::new(AtomicUsize::new(0)),
            progress_cb: callbacks.on_progress,
            log_cb: callbacks.on_calibration_log,
            pool_accounts,
            control: config.control,
            first_err: Mutex::new(None),
            cancelled_flag: AtomicBool::new(false),
            handles: Mutex::new(Vec::new()),
            abort_handles: Mutex::new(Vec::new()),
            pool_key: config.pool_key,
            drive_id: config.drive_id,
            is_team_drive: config.is_team_drive,
            strategy: config.strategy,
            cooldown_base_secs: config.cooldown_base_secs,
            lo_hint,
        }
    }

    fn is_stopping(&self) -> bool {
        self.done_flag.load(Ordering::SeqCst)
            || self.cancelled_flag.load(Ordering::Relaxed)
            || self.first_err.lock().is_some()
    }

    pub(super) fn signal_done(&self) {
        self.done_flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
        self.done_notify.notify_waiters();
    }

    pub(super) fn signal_cancelled(&self) {
        self.cancelled_flag.store(true, Ordering::Relaxed);
        self.signal_done();
    }

    pub(super) fn register_abort_handle(&self, abort_handle: tokio::task::AbortHandle) {
        let mut abort_handles = self.abort_handles.lock();
        if self.done_flag.load(Ordering::SeqCst) {
            drop(abort_handles);
            abort_handle.abort();
        } else {
            abort_handles.push(abort_handle);
        }
    }

    pub(super) fn register_worker_handle(&self, jh: tokio::task::JoinHandle<()>) {
        let abort_handle = jh.abort_handle();
        let mut abort_handles = self.abort_handles.lock();
        if self.done_flag.load(Ordering::SeqCst) {
            drop(abort_handles);
            jh.abort();
            return;
        }
        abort_handles.push(abort_handle);
        drop(abort_handles);
        self.handles.lock().push(jh);
    }
}
