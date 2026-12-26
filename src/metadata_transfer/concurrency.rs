use crate::job_control::JobControl;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct AdaptiveSlotLimiter {
    active_conc: Arc<AtomicUsize>,
    inflight: Arc<AtomicUsize>,
    rl_streak: Arc<AtomicUsize>,
    slot_notify: Arc<tokio::sync::Notify>,
}

pub(crate) struct SlotGuard {
    inflight: Arc<AtomicUsize>,
    slot_notify: Arc<tokio::sync::Notify>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.inflight.fetch_sub(1, Ordering::Release);
        self.slot_notify.notify_one();
    }
}

impl AdaptiveSlotLimiter {
    pub(crate) fn new(initial_concurrency: usize) -> Self {
        Self {
            active_conc: Arc::new(AtomicUsize::new(initial_concurrency.max(1))),
            inflight: Arc::new(AtomicUsize::new(0)),
            rl_streak: Arc::new(AtomicUsize::new(0)),
            slot_notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(crate) fn current_cap(&self) -> usize {
        self.active_conc.load(Ordering::Relaxed).max(1)
    }

    #[cfg(test)]
    pub(crate) fn inflight(&self) -> usize {
        self.inflight.load(Ordering::Acquire)
    }

    /// Acquires a concurrency slot, parking while at capacity or paused.
    /// Returns `None` if `ctrl` is cancelled before a slot is acquired.
    pub(crate) async fn acquire(&self, ctrl: &JobControl) -> Option<SlotGuard> {
        loop {
            if ctrl.wait_if_paused_or_cancelled().await {
                return None;
            }
            let notified = self.slot_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            let cur_cap = self.active_conc.load(Ordering::Relaxed).max(1);
            let cur_in = self.inflight.load(Ordering::Acquire);
            if cur_in < cur_cap {
                if self
                    .inflight
                    .compare_exchange(cur_in, cur_in + 1, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
                {
                    return Some(SlotGuard {
                        inflight: Arc::clone(&self.inflight),
                        slot_notify: Arc::clone(&self.slot_notify),
                    });
                }
                continue;
            }
            tokio::select! {
                _ = notified => {}
                _ = ctrl.cancelled() => return None,
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }

    pub(crate) fn record_success(&self) {
        self.rl_streak.store(0, Ordering::Relaxed);
    }

    /// Records a 429 rate-limit error. After 2 consecutive 429s, halves concurrency down to a floor of 2.
    /// Returns `Some((prev, next))` when concurrency was reduced.
    pub(crate) fn record_rate_limit(&self) -> Option<(usize, usize)> {
        let streak = self.rl_streak.fetch_add(1, Ordering::Relaxed) + 1;
        if streak >= 2 {
            self.rl_streak.store(0, Ordering::Relaxed);
            let prev = self.active_conc.load(Ordering::Relaxed);
            if prev > 2 {
                let next = (prev / 2).max(2);
                if self
                    .active_conc
                    .compare_exchange(prev, next, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
                {
                    return Some((prev, next));
                }
            }
        }
        None
    }
}

pub(crate) struct CancelOnDrop {
    ctrl: Option<Arc<JobControl>>,
}

impl CancelOnDrop {
    pub(crate) fn new(ctrl: Arc<JobControl>) -> Self {
        Self { ctrl: Some(ctrl) }
    }

    pub(crate) fn disarm(&mut self) {
        self.ctrl = None;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(ctrl) = self.ctrl.take() {
            ctrl.cancel();
        }
    }
}
