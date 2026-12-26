use super::ShardedPullRuntime;
use crate::gdrive::{RampDecision, RampUpCalibrator};
use parking_lot::Mutex;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

impl ShardedPullRuntime {
    /// Optional live ramp-up calibration supervisor (samples every 4s when `plan.calibrate == true`).
    pub(in crate::gdrive::tree) fn spawn_calibration_supervisor(
        self: &Arc<Self>,
        calibrator_state: Arc<Mutex<RampUpCalibrator>>,
        effective_initial: usize,
    ) -> tokio::task::JoinHandle<()> {
        let rt = self.clone();
        let jh = tokio::spawn(async move {
            let mut spawned_max = effective_initial;
            let mut prev_nodes = rt.nodes_counter.load(Ordering::Relaxed);
            let mut prev_pages = rt.pages_counter.load(Ordering::Relaxed);
            let mut prev_rl = rt.rate_limit_counter.load(Ordering::Relaxed);
            let mut last_tick = Instant::now();

            loop {
                if rt.is_stopping() {
                    break;
                }
                if rt.control.as_deref().is_some_and(|c| c.is_cancelled()) {
                    rt.signal_cancelled();
                    break;
                }
                let tick_interval = rt.hub.tree().calibration_interval();
                let _ = tokio::time::timeout(tick_interval, rt.done_notify.notified()).await;
                if rt.is_stopping() {
                    break;
                }
                if rt.control.as_deref().is_some_and(|c| c.is_cancelled()) {
                    rt.signal_cancelled();
                    break;
                }
                if rt.control.as_deref().is_some_and(|c| c.is_paused()) {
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
        });
        self.register_abort_handle(jh.abort_handle());
        jh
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
}
