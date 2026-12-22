use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

/// Waits until `rx` observes `true`. If all senders are dropped without sending `true`,
/// this pends indefinitely so test harnesses that drop `_shutdown_tx` do not spuriously
/// trigger shutdown.
pub async fn wait_for_shutdown(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    if rx.wait_for(|&shutting_down| shutting_down).await.is_err() && !*rx.borrow() {
        std::future::pending::<()>().await;
    }
}

pub struct JobControl {
    cancelled: AtomicBool,
    paused: AtomicBool,
    notify: tokio::sync::Notify,
    timing: Mutex<(u64, Option<Instant>)>,
    children: Mutex<Vec<Weak<JobControl>>>,
}

impl Default for JobControl {
    fn default() -> Self {
        Self::new()
    }
}

impl JobControl {
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            notify: tokio::sync::Notify::new(),
            timing: Mutex::new((0, Some(Instant::now()))),
            children: Mutex::new(Vec::new()),
        }
    }

    /// Registers a child `JobControl` so that cancelling `self` immediately cancels `child`.
    /// If `self` is already cancelled, `child` is cancelled immediately with no TOCTOU gap.
    pub fn link_child(&self, child: &Arc<JobControl>) {
        {
            let mut guard = self.children.lock();
            guard.retain(|w| w.strong_count() > 0);
            guard.push(Arc::downgrade(child));
        }
        if self.is_cancelled() {
            child.cancel();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        let mut t = self.timing.lock();
        if let Some(since) = t.1.take() {
            t.0 += since.elapsed().as_secs();
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        let mut t = self.timing.lock();
        if t.1.is_none() {
            t.1 = Some(Instant::now());
        }
        drop(t);
        self.notify.notify_waiters();
    }

    pub fn cancel(&self) {
        let was_cancelled = self.cancelled.swap(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
        if !was_cancelled {
            let children: Vec<Arc<JobControl>> = {
                let mut guard = self.children.lock();
                guard.retain(|w| w.strong_count() > 0);
                guard.iter().filter_map(|w| w.upgrade()).collect()
            };
            for child in children {
                child.cancel();
            }
        }
    }

    pub fn elapsed_seconds(&self) -> u64 {
        let t = self.timing.lock();
        t.0 + t.1.map(|s| s.elapsed().as_secs()).unwrap_or(0)
    }

    /// Resolves as soon as this job is cancelled.
    pub async fn cancelled(&self) {
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    /// Parks cleanly while paused; returns `true` if cancelled, `false` if safe to proceed.
    pub async fn wait_if_paused_or_cancelled(&self) -> bool {
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return true;
            }
            if !self.paused.load(Ordering::SeqCst) {
                return self.cancelled.load(Ordering::SeqCst);
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.cancelled.load(Ordering::SeqCst) {
                return true;
            }
            if !self.paused.load(Ordering::SeqCst) {
                return self.cancelled.load(Ordering::SeqCst);
            }
            notified.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_job_control_link_child_propagates_cancel() {
        let parent = Arc::new(JobControl::new());
        let child = Arc::new(JobControl::new());
        parent.link_child(&child);
        assert!(!child.is_cancelled());

        parent.cancel();
        assert!(parent.is_cancelled());
        assert!(child.is_cancelled());

        let late_child = Arc::new(JobControl::new());
        parent.link_child(&late_child);
        assert!(late_child.is_cancelled());
    }
}
