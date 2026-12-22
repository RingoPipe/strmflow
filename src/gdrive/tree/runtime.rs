use super::super::pool::{PoolBeginOutcome, PoolSelectionOutcome, MAX_RATE_LIMIT_FAILOVER_HITS};
use super::super::{
    AbortReason, GoogleDriveHub, PoolErrorKind, RampDecision, RampUpCalibrator, RequestAbortCtx,
};
use super::shard::{ShardExecCtx, ShardPullOutcome, ShardSplitCtx, TimeShard};
use super::{PooledPullResult, ShardedPullCallbacks, ShardedPullConfig};
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_SHARD_REQUEUES: u8 = 3;

struct ActiveWorkerGuard(Arc<AtomicUsize>, Arc<tokio::sync::Notify>);
impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.notify_waiters();
    }
}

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

    pub(super) fn spawn_worker(self: &Arc<Self>, worker_idx: usize) {
        let rt = self.clone();
        let jh = tokio::spawn(async move {
            rt.run_worker_loop(worker_idx).await;
        });
        self.handles.lock().push(jh);
    }

    async fn run_worker_loop(self: Arc<Self>, worker_idx: usize) {
        let split_ctx = ShardSplitCtx {
            queue: self.queue.clone(),
            active_workers: self.active_workers.clone(),
            target_workers: self.target_workers.clone(),
            lo_hint: self.lo_hint,
        };
        let shard_progress = {
            let cb = self.progress_cb.clone();
            let tw = self.target_workers.clone();
            let cf = self.calibrating_flag.clone();
            move |p: usize, n: usize| {
                cb(p, n, tw.load(Ordering::Relaxed), cf.load(Ordering::Relaxed));
            }
        };

        while let Some(shard) = self.pop_next_shard(worker_idx).await {
            let _worker_guard = ActiveWorkerGuard(self.active_workers.clone(), self.notify.clone());
            if !self
                .execute_shard_with_failover(&shard, &split_ctx, &shard_progress)
                .await
            {
                break;
            }
        }
    }

    async fn pop_next_shard(&self, worker_idx: usize) -> Option<TimeShard> {
        loop {
            if self.is_stopping() {
                return None;
            }
            // Graceful scale-down: workers above target_workers exit cleanly between shards
            if worker_idx >= self.target_workers.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(ref c) = self.control {
                if c.wait_if_paused_or_cancelled().await {
                    self.signal_cancelled();
                    return None;
                }
            }
            let popped = {
                let mut ql = self.queue.lock();
                if let Some(s) = ql.pop_front() {
                    self.active_workers.fetch_add(1, Ordering::SeqCst);
                    Some(s)
                } else {
                    None
                }
            };
            if popped.is_some() {
                return popped;
            }
            if self.active_workers.load(Ordering::SeqCst) == 0 {
                self.signal_done();
                return None;
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), self.notify.notified()).await;
        }
    }

    /// Executes one shard with account-pool failover. Returns `true` to keep processing shards,
    /// or `false` if the worker should exit (cancellation, peer abort, or shard failure).
    async fn execute_shard_with_failover(
        &self,
        shard: &TimeShard,
        split_ctx: &ShardSplitCtx,
        shard_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> bool {
        let mut tried = HashSet::new();
        let max_try = self.pool_accounts.len().clamp(1, 5);
        let mut attempts = 0usize;
        let mut cooldown_waits = 0usize;
        let mut rate_limit_hits = 0usize;
        let mut last_kind: Option<PoolErrorKind> = None;
        let mut last_e = anyhow!("号池内无可用账号");
        let abort_ctx = RequestAbortCtx::new(
            self.control.as_deref(),
            Some(self.done_flag.as_ref()),
            Some(self.done_notify.as_ref()),
        );

        while attempts < max_try {
            if let Some(ref c) = self.control {
                if c.wait_if_paused_or_cancelled().await {
                    self.signal_cancelled();
                    return false;
                }
            }
            if self.is_stopping() {
                return false;
            }
            let (idx, call_guard) = match self.hub.pool().select_and_begin_from_pool(
                &self.pool_key,
                self.strategy,
                &self.pool_accounts,
                &self.drive_id,
                &tried,
                false,
            ) {
                PoolBeginOutcome::Ready(idx, call_guard) => (idx, call_guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    let remaining = earliest_until.saturating_duration_since(Instant::now());
                    if cooldown_waits == 0 && remaining <= self.hub.inner.max_pool_cooldown_wait() {
                        cooldown_waits += 1;
                        if let Some(reason) =
                            abort_ctx.sleep_until_interruptible(earliest_until).await
                        {
                            if reason == AbortReason::UserCancelled {
                                self.signal_cancelled();
                            }
                            return false;
                        }
                        continue;
                    }
                    if attempts == 0 {
                        last_e = super::super::pool::format_all_cooling_error(remaining);
                        last_kind = Some(PoolErrorKind::RateLimited);
                    }
                    break;
                }
                PoolBeginOutcome::Unavailable => break,
            };
            attempts += 1;
            let acc = &self.pool_accounts[idx];
            tried.insert(acc.id.clone());
            let exec_ctx = ShardExecCtx {
                abort_ctx: RequestAbortCtx::new(
                    self.control.as_deref(),
                    Some(self.done_flag.as_ref()),
                    Some(self.done_notify.as_ref()),
                ),
                pages_counter: &self.pages_counter,
                nodes_counter: &self.nodes_counter,
                split_ctx: Some(split_ctx),
                on_progress: shard_progress,
            };
            let res = self
                .hub
                .tree()
                .pull_single_time_shard(acc, &self.drive_id, self.is_team_drive, shard, &exec_ctx)
                .await;

            match res {
                Ok(ShardPullOutcome::Completed(batch, split_subs)) => {
                    call_guard.mark_success();
                    self.merge_shard_results(batch, split_subs);
                    return true;
                }
                Ok(ShardPullOutcome::Cancelled) => {
                    call_guard.mark_success();
                    self.signal_cancelled();
                    return false;
                }
                Ok(ShardPullOutcome::PeerAborted) => {
                    drop(call_guard);
                    return false;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = super::super::classify_drive_scoped_error(&msg);
                    last_kind = Some(kind);
                    if kind == PoolErrorKind::RateLimited {
                        self.rate_limit_counter.fetch_add(1, Ordering::Relaxed);
                        rate_limit_hits += 1;
                    }
                    call_guard.mark_error();
                    self.hub.pool().record_pool_error(
                        &acc.id,
                        &self.drive_id,
                        kind,
                        self.cooldown_base_secs,
                        &msg,
                    );
                    last_e = e;
                    if kind == PoolErrorKind::Fatal
                        || rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS
                    {
                        break;
                    }
                }
            }
        }

        if let Some(keep_running) = self
            .try_requeue_shard_after_wait(shard, last_kind, &abort_ctx)
            .await
        {
            return keep_running;
        }

        let mut slot = self.first_err.lock();
        if slot.is_none() {
            *slot = Some(last_e);
        }
        drop(slot);
        self.signal_done();
        false
    }

    async fn try_requeue_shard_after_wait(
        &self,
        shard: &TimeShard,
        last_kind: Option<PoolErrorKind>,
        abort_ctx: &RequestAbortCtx<'_>,
    ) -> Option<bool> {
        if shard.retry_count >= MAX_SHARD_REQUEUES
            || self.is_stopping()
            || !matches!(
                last_kind,
                Some(PoolErrorKind::RateLimited | PoolErrorKind::Transient)
            )
        {
            return None;
        }
        let empty = HashSet::new();
        match self.hub.pool().peek_pool_selection(
            &self.pool_key,
            self.strategy,
            &self.pool_accounts,
            &self.drive_id,
            &empty,
            false,
        ) {
            PoolSelectionOutcome::AllCooling { earliest_until } => {
                let remaining = earliest_until.saturating_duration_since(Instant::now());
                if remaining > self.hub.inner.max_pool_cooldown_wait() {
                    return None;
                }
                if let Some(reason) = abort_ctx.sleep_until_interruptible(earliest_until).await {
                    if reason == AbortReason::UserCancelled {
                        self.signal_cancelled();
                    }
                    return Some(false);
                }
            }
            PoolSelectionOutcome::Unavailable => return None,
            PoolSelectionOutcome::Ready(_) => {
                let backoff = self
                    .hub
                    .inner
                    .compute_backoff_duration(500 * (u64::from(shard.retry_count) + 1));
                if let Some(reason) = abort_ctx.sleep_interruptible(backoff).await {
                    if reason == AbortReason::UserCancelled {
                        self.signal_cancelled();
                    }
                    return Some(false);
                }
            }
        }
        if self.is_stopping() {
            return Some(false);
        }
        let mut requeued = shard.clone();
        requeued.retry_count = requeued.retry_count.saturating_add(1);
        self.queue.lock().push_back(requeued);
        self.notify.notify_waiters();
        Some(true)
    }

    fn merge_shard_results(&self, batch: Vec<CloudNode>, split_subs: Option<Vec<TimeShard>>) {
        {
            let mut map = self.collected.lock();
            for n in batch {
                map.insert(n.id.clone(), n);
            }
        }
        if let Some(subs) = split_subs {
            {
                let mut ql = self.queue.lock();
                for sub in subs {
                    ql.push_back(sub);
                }
            }
            self.notify.notify_waiters();
        }
    }

    /// Optional live ramp-up calibration supervisor (samples every 4s when `plan.calibrate == true`).
    pub(super) fn spawn_calibration_supervisor(
        self: &Arc<Self>,
        calibrator_state: Arc<Mutex<RampUpCalibrator>>,
        effective_initial: usize,
    ) -> tokio::task::JoinHandle<()> {
        let rt = self.clone();
        tokio::spawn(async move {
            let mut spawned_max = effective_initial;
            let mut prev_nodes = rt.nodes_counter.load(Ordering::Relaxed);
            let mut prev_pages = rt.pages_counter.load(Ordering::Relaxed);
            let mut prev_rl = rt.rate_limit_counter.load(Ordering::Relaxed);
            let mut last_tick = Instant::now();

            loop {
                if rt.done_flag.load(Ordering::SeqCst) {
                    break;
                }
                let tick_interval = rt.hub.tree().calibration_interval();
                let _ = tokio::time::timeout(tick_interval, rt.done_notify.notified()).await;
                if rt.done_flag.load(Ordering::SeqCst) {
                    break;
                }
                if rt
                    .control
                    .as_deref()
                    .map(|c| c.is_paused())
                    .unwrap_or(false)
                {
                    last_tick = Instant::now();
                    prev_nodes = rt.nodes_counter.load(Ordering::Relaxed);
                    prev_pages = rt.pages_counter.load(Ordering::Relaxed);
                    prev_rl = rt.rate_limit_counter.load(Ordering::Relaxed);
                    continue;
                }

                let elapsed = last_tick.elapsed().as_secs_f64();
                last_tick = Instant::now();
                let cur_nodes = rt.nodes_counter.load(Ordering::Relaxed);
                let cur_pages = rt.pages_counter.load(Ordering::Relaxed);
                let cur_rl = rt.rate_limit_counter.load(Ordering::Relaxed);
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
                    let mut cal = calibrator_state.lock();
                    let cur_w = cal.current_workers;
                    let nps = d_nodes as f64 / elapsed.max(0.1);
                    let dec = cal.evaluate_window(d_nodes, d_pages, elapsed, d_rl);
                    (dec, cur_w, nps)
                };

                if rt.apply_ramp_decision(decision, prev_w_log, window_nps, &mut spawned_max) {
                    break;
                }
            }
        })
    }

    fn apply_ramp_decision(
        self: &Arc<Self>,
        decision: RampDecision,
        prev_w_log: usize,
        window_nps: f64,
        spawned_max: &mut usize,
    ) -> bool {
        match decision {
            RampDecision::ScaleUp(new_w) => {
                self.target_workers.store(new_w, Ordering::SeqCst);
                for idx in *spawned_max..new_w {
                    if self.done_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    self.spawn_worker(idx);
                }
                if new_w > *spawned_max {
                    *spawned_max = new_w;
                }
                self.notify.notify_waiters();
                (self.log_cb)(format!(
                    "[探顶校对] {} 流窗口吞吐 {:.0} 节点/s → 实时扩容至 {} 流",
                    prev_w_log, window_nps, new_w
                ));
                false
            }
            RampDecision::BackoffAndLock(locked_w) => {
                self.target_workers.store(locked_w, Ordering::SeqCst);
                self.calibrating_flag.store(false, Ordering::SeqCst);
                self.notify.notify_waiters();
                (self.log_cb)(format!(
                    "[探顶校对] {} 流触发限流，已回退并锁定最优流数：{} 流",
                    prev_w_log, locked_w
                ));
                true
            }
            RampDecision::PlateauLock(locked_w) => {
                self.target_workers.store(locked_w, Ordering::SeqCst);
                self.calibrating_flag.store(false, Ordering::SeqCst);
                self.notify.notify_waiters();
                (self.log_cb)(format!(
                    "[探顶校对] 吞吐已达平台甜点（本窗口 {:.0} 节点/s），锁定最优流数：{} 流",
                    window_nps, locked_w
                ));
                true
            }
            RampDecision::KeepMeasuring => false,
        }
    }

    pub(in crate::gdrive) async fn drain_workers(
        &self,
        supervisor_handle: Option<tokio::task::JoinHandle<()>>,
    ) {
        loop {
            let batch: Vec<tokio::task::JoinHandle<()>> = self.handles.lock().drain(..).collect();
            if batch.is_empty() {
                if self.is_stopping() {
                    break;
                }
                let _ =
                    tokio::time::timeout(Duration::from_millis(100), self.done_notify.notified())
                        .await;
                let still_empty = self.handles.lock().is_empty();
                if still_empty
                    && self.active_workers.load(Ordering::SeqCst) == 0
                    && self.queue.lock().is_empty()
                {
                    self.done_flag.store(true, Ordering::SeqCst);
                    self.done_notify.notify_waiters();
                    break;
                }
                continue;
            }
            for jh in batch {
                let _ = jh.await;
            }
            if self.active_workers.load(Ordering::SeqCst) == 0 && self.queue.lock().is_empty() {
                self.done_flag.store(true, Ordering::SeqCst);
                self.done_notify.notify_waiters();
                break;
            }
        }

        if let Some(sup) = supervisor_handle {
            self.done_flag.store(true, Ordering::SeqCst);
            self.done_notify.notify_waiters();
            let _ = sup.await;
        }
        // Await any straggler worker handle spawned right before done_flag
        let leftovers: Vec<_> = self.handles.lock().drain(..).collect();
        for jh in leftovers {
            let _ = jh.await;
        }
    }

    pub(in crate::gdrive) fn finalize_pull_result(
        self: Arc<Self>,
        start_token: String,
        calibrator_state: &Mutex<RampUpCalibrator>,
        calibrate: bool,
        pull_started: Instant,
    ) -> Result<Option<PooledPullResult>> {
        if self.cancelled_flag.load(Ordering::Relaxed)
            || self
                .control
                .as_deref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
        {
            return Ok(None);
        }
        if let Some(err) = self.first_err.lock().take() {
            return Err(err);
        }

        let nodes: Vec<CloudNode> = std::mem::take(&mut *self.collected.lock())
            .into_values()
            .collect();
        let pull_elapsed = pull_started.elapsed().as_secs_f64();
        let (final_calibrated, calibration_finalized) = if calibrate {
            let (w, fin) = calibrator_state
                .lock()
                .finalize_calibration(nodes.len(), pull_elapsed);
            (Some(w), fin)
        } else {
            (None, true)
        };
        let used_workers =
            final_calibrated.unwrap_or_else(|| self.target_workers.load(Ordering::Relaxed));
        Ok(Some(PooledPullResult {
            start_token,
            nodes,
            used_workers,
            calibrated_workers: final_calibrated,
            calibration_finalized,
        }))
    }
}
