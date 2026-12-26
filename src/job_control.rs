use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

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
    timing: Mutex<(Duration, Option<Instant>)>,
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
            timing: Mutex::new((Duration::ZERO, Some(Instant::now()))),
            children: Mutex::new(Vec::new()),
        }
    }

    /// Registers a child `JobControl` so that cancelling `self` immediately cancels `child`.
    /// If `self` is already cancelled, `child` is cancelled immediately with no TOCTOU gap.
    pub fn link_child(&self, child: &Arc<JobControl>) {
        if std::ptr::eq(self, Arc::as_ptr(child)) {
            return;
        }
        if self.is_cancelled() {
            child.cancel();
            return;
        }
        let cancelled_while_locking = {
            let mut guard = self.children.lock();
            if self.is_cancelled() {
                // Leave pre-existing entries intact so an in-progress cancel() still drains
                // and cancels them before returning.
                true
            } else {
                guard.retain(|w| w.strong_count() > 0);
                let weak = Arc::downgrade(child);
                if !guard.iter().any(|w| w.ptr_eq(&weak)) {
                    guard.push(weak);
                }
                false
            }
        };
        if cancelled_while_locking {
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
        if self.is_cancelled() {
            return;
        }
        self.paused.store(true, Ordering::SeqCst);
        if self.is_cancelled() {
            self.paused.store(false, Ordering::SeqCst);
            self.notify.notify_waiters();
            return;
        }
        let mut t = self.timing.lock();
        if self.paused.load(Ordering::SeqCst) {
            if let Some(since) = t.1.take() {
                t.0 = t.0.saturating_add(since.elapsed());
            }
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        if !self.is_cancelled() {
            let mut t = self.timing.lock();
            if !self.paused.load(Ordering::SeqCst) && !self.is_cancelled() && t.1.is_none() {
                t.1 = Some(Instant::now());
            }
        }
        self.notify.notify_waiters();
    }

    fn cancel_self_and_take_children(&self) -> Vec<Arc<JobControl>> {
        let was_cancelled = self.cancelled.swap(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
        if was_cancelled {
            return Vec::new();
        }
        let mut guard = self.children.lock();
        guard.drain(..).filter_map(|w| w.upgrade()).collect()
    }

    pub fn cancel(&self) {
        let mut pending = self.cancel_self_and_take_children();
        while let Some(child) = pending.pop() {
            pending.extend(child.cancel_self_and_take_children());
        }
    }

    pub fn elapsed_seconds(&self) -> u64 {
        let t = self.timing.lock();
        let active = t.1.map(|s| s.elapsed()).unwrap_or_default();
        t.0.saturating_add(active).as_secs()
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

    #[test]
    fn test_job_control_default_and_state_transition_idempotency() {
        let jc = JobControl::default();
        assert!(!jc.is_paused());
        assert!(!jc.is_cancelled());
        let initial_elapsed = jc.elapsed_seconds();

        // Repeated pause and resume calls are idempotent.
        jc.pause();
        assert!(jc.is_paused());
        jc.pause();
        assert!(jc.is_paused());
        let paused_elapsed = jc.elapsed_seconds();
        assert!(paused_elapsed >= initial_elapsed);

        jc.resume();
        assert!(!jc.is_paused());
        jc.resume();
        assert!(!jc.is_paused());

        // Cancel clears paused state and is idempotent across repeated calls.
        jc.pause();
        assert!(jc.is_paused());
        jc.cancel();
        assert!(jc.is_cancelled());
        assert!(!jc.is_paused());
        jc.cancel();
        assert!(jc.is_cancelled());
        assert!(!jc.is_paused());
    }

    #[tokio::test]
    async fn test_job_control_pause_resume_and_cancel_waiter_semantics() {
        let jc = Arc::new(JobControl::new());

        // Active job returns false immediately.
        assert!(!jc.wait_if_paused_or_cancelled().await);

        // Pausing parks waiters until resumed, then returns false.
        jc.pause();
        let jc_wait = Arc::clone(&jc);
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_clone = Arc::clone(&entered);
        let handle = tokio::spawn(async move {
            entered_clone.notify_one();
            jc_wait.wait_if_paused_or_cancelled().await
        });
        entered.notified().await;
        tokio::task::yield_now().await;
        assert!(!handle.is_finished());

        jc.resume();
        let cancelled = tokio::time::timeout(std::time::Duration::from_secs(2), handle)
            .await
            .expect("waiter should wake on resume")
            .expect("waiter task should not panic");
        assert!(!cancelled);

        // Pausing then cancelling wakes waiter with true.
        jc.pause();
        let jc_cancel_wait = Arc::clone(&jc);
        let cancel_handle =
            tokio::spawn(async move { jc_cancel_wait.wait_if_paused_or_cancelled().await });
        tokio::task::yield_now().await;
        jc.cancel();
        let cancelled = tokio::time::timeout(std::time::Duration::from_secs(2), cancel_handle)
            .await
            .expect("waiter should wake on cancel")
            .expect("waiter task should not panic");
        assert!(cancelled);

        // Cancellation takes precedence even if pause() is called after cancel().
        jc.pause();
        assert!(jc.is_cancelled());
        assert!(jc.wait_if_paused_or_cancelled().await);
    }

    #[tokio::test]
    async fn test_job_control_cancelled_future_ignores_pause_resume_and_resolves_on_cancel() {
        let jc = Arc::new(JobControl::new());
        let jc_clone = Arc::clone(&jc);
        let waiter = tokio::spawn(async move {
            jc_clone.cancelled().await;
        });

        jc.pause();
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        jc.resume();
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        jc.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
            .await
            .expect("cancelled() must resolve when cancel() is called")
            .expect("cancelled waiter should not panic");

        // Already-cancelled job resolves cancelled() immediately.
        tokio::time::timeout(std::time::Duration::from_secs(2), jc.cancelled())
            .await
            .expect("already cancelled job must resolve immediately");
    }

    #[test]
    fn test_job_control_hierarchy_pruning_and_unidirectional_cancel() {
        let parent = Arc::new(JobControl::new());
        let child_a = Arc::new(JobControl::new());
        let child_b = Arc::new(JobControl::new());
        let grandchild = Arc::new(JobControl::new());
        let ephemeral = Arc::new(JobControl::new());

        parent.link_child(&ephemeral);
        drop(ephemeral);

        parent.link_child(&child_a);
        parent.link_child(&child_b);
        child_a.link_child(&grandchild);

        // Cancelling a child does not cancel the parent or sibling.
        child_b.cancel();
        assert!(child_b.is_cancelled());
        assert!(!parent.is_cancelled());
        assert!(!child_a.is_cancelled());
        assert!(!grandchild.is_cancelled());

        // Cancelling the parent cascades to child_a and grandchild and prunes dropped children.
        parent.cancel();
        assert!(parent.is_cancelled());
        assert!(child_a.is_cancelled());
        assert!(grandchild.is_cancelled());
        assert!(parent.children.lock().iter().all(|w| w.strong_count() > 0));
    }

    #[tokio::test]
    async fn test_wait_for_shutdown_semantics() {
        // Returns immediately when channel already holds true.
        let (tx_done, mut rx_done) = tokio::sync::watch::channel(true);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            wait_for_shutdown(&mut rx_done),
        )
        .await
        .expect("already-true watch channel must return immediately");
        drop(tx_done);

        // Returns immediately when true was sent and sender was dropped beforehand.
        let (tx_dropped_true, mut rx_dropped_true) = tokio::sync::watch::channel(false);
        tx_dropped_true.send(true).unwrap();
        drop(tx_dropped_true);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            wait_for_shutdown(&mut rx_dropped_true),
        )
        .await
        .expect("dropped sender after true must return immediately");

        // Ignores false updates and resolves on true.
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let waiter = tokio::spawn(async move {
            wait_for_shutdown(&mut rx).await;
        });
        tx.send(false).unwrap();
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        tx.send(true).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
            .await
            .expect("sending true must resolve wait_for_shutdown")
            .expect("wait_for_shutdown task should not panic");

        // Dropping all senders while value is false must pend indefinitely instead of resolving.
        let (tx_drop_false, mut rx_drop_false) = tokio::sync::watch::channel(false);
        drop(tx_drop_false);
        let timed_out = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            wait_for_shutdown(&mut rx_drop_false),
        )
        .await
        .is_err();
        assert!(
            timed_out,
            "dropping sender without sending true must keep wait_for_shutdown pending"
        );
    }

    #[tokio::test]
    async fn test_job_control_concurrent_waiters_and_child_linking() {
        let parent = Arc::new(JobControl::new());
        parent.pause();

        let waiter_count = 8;
        let barrier = Arc::new(tokio::sync::Barrier::new(waiter_count + 2));
        let mut waiter_handles = Vec::with_capacity(waiter_count);

        for _ in 0..waiter_count {
            let jc = Arc::clone(&parent);
            let b = Arc::clone(&barrier);
            waiter_handles.push(tokio::spawn(async move {
                b.wait().await;
                jc.wait_if_paused_or_cancelled().await
            }));
        }

        let children: Vec<Arc<JobControl>> = (0..6).map(|_| Arc::new(JobControl::new())).collect();
        let parent_for_links = Arc::clone(&parent);
        let children_for_links = children.clone();
        let b_link = Arc::clone(&barrier);
        let linker = tokio::spawn(async move {
            b_link.wait().await;
            for child in &children_for_links {
                parent_for_links.link_child(child);
            }
        });

        barrier.wait().await;
        parent.resume();
        parent.pause();
        parent.cancel();

        tokio::time::timeout(std::time::Duration::from_secs(2), linker)
            .await
            .expect("linker task should complete")
            .expect("linker task should not panic");

        for handle in waiter_handles {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), handle)
                .await
                .expect("every waiter must unblock without deadlock")
                .expect("waiter task should not panic");
        }

        assert!(parent.is_cancelled());
        for child in &children {
            assert!(
                child.is_cancelled(),
                "every concurrently linked child must observe parent cancellation"
            );
        }
    }

    #[test]
    fn test_job_control_drop_semantics_and_weak_pruning() {
        // Dropping a parent without cancelling must leave linked children active.
        let child = Arc::new(JobControl::new());
        {
            let parent = Arc::new(JobControl::new());
            parent.link_child(&child);
        }
        assert!(!child.is_cancelled());
        assert!(!child.is_paused());

        // Dropping children before subsequent link_child prunes stale weak entries.
        let parent = Arc::new(JobControl::new());
        let dropped_a = Arc::new(JobControl::new());
        let dropped_b = Arc::new(JobControl::new());
        parent.link_child(&dropped_a);
        parent.link_child(&dropped_b);
        assert_eq!(parent.children.lock().len(), 2);
        drop(dropped_a);
        drop(dropped_b);

        let survivor = Arc::new(JobControl::new());
        parent.link_child(&survivor);
        assert_eq!(
            parent.children.lock().len(),
            1,
            "dropped children must be pruned on next link_child"
        );

        // Cancelling drains children and subsequent link_child does not retain new weak entries.
        parent.cancel();
        assert!(survivor.is_cancelled());
        assert!(
            parent.children.lock().is_empty(),
            "cancel must drain registered weak children"
        );

        let late_child = Arc::new(JobControl::new());
        parent.link_child(&late_child);
        assert!(late_child.is_cancelled());
        assert!(
            parent.children.lock().is_empty(),
            "linking to an already-cancelled parent must not retain weak entries"
        );
    }

    #[test]
    fn test_job_control_mutual_link_cycle_terminates_without_recursion_overflow() {
        let a = Arc::new(JobControl::new());
        let b = Arc::new(JobControl::new());
        a.link_child(&b);
        b.link_child(&a);

        a.cancel();
        assert!(a.is_cancelled());
        assert!(b.is_cancelled());
        assert!(a.children.lock().is_empty());
        assert!(b.children.lock().is_empty());
    }

    #[tokio::test]
    async fn test_job_control_dropped_waiter_futures_do_not_break_notifications() {
        let jc = Arc::new(JobControl::new());
        jc.pause();

        // Drop a wait_if_paused_or_cancelled future mid-wait via timeout.
        let timed_out = tokio::time::timeout(
            std::time::Duration::from_millis(20),
            jc.wait_if_paused_or_cancelled(),
        )
        .await
        .is_err();
        assert!(timed_out);

        // Drop a cancelled() future mid-wait via timeout.
        let cancel_timed_out =
            tokio::time::timeout(std::time::Duration::from_millis(20), jc.cancelled())
                .await
                .is_err();
        assert!(cancel_timed_out);

        // Remaining waiters still observe resume and cancel cleanly.
        let jc_resume = Arc::clone(&jc);
        let resume_handle =
            tokio::spawn(async move { jc_resume.wait_if_paused_or_cancelled().await });
        let jc_cancel = Arc::clone(&jc);
        let cancel_handle = tokio::spawn(async move {
            jc_cancel.cancelled().await;
        });

        jc.resume();
        let was_cancelled = tokio::time::timeout(std::time::Duration::from_secs(2), resume_handle)
            .await
            .expect("resume waiter should wake after dropped waiter")
            .expect("resume waiter should not panic");
        assert!(!was_cancelled);
        assert!(!cancel_handle.is_finished());

        jc.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(2), cancel_handle)
            .await
            .expect("cancelled waiter should wake after dropped waiter")
            .expect("cancelled waiter should not panic");
    }

    #[tokio::test]
    async fn test_wait_for_shutdown_pends_when_sender_dropped_while_awaiting() {
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_c = Arc::clone(&entered);

        let waiter = tokio::spawn(async move {
            entered_c.notify_one();
            wait_for_shutdown(&mut rx).await;
        });
        entered.notified().await;
        drop(tx);

        let timed_out = tokio::time::timeout(std::time::Duration::from_millis(50), waiter)
            .await
            .is_err();
        assert!(
            timed_out,
            "wait_for_shutdown must remain pending when sender is dropped mid-await"
        );
    }

    #[test]
    fn test_job_control_deep_chain_cancels_iteratively_without_stack_overflow() {
        let root = Arc::new(JobControl::new());
        let mut nodes = Vec::with_capacity(5_000);
        let mut prev = Arc::clone(&root);
        for _ in 0..5_000 {
            let next = Arc::new(JobControl::new());
            prev.link_child(&next);
            nodes.push(Arc::clone(&next));
            prev = next;
        }

        root.cancel();
        assert!(root.is_cancelled());
        assert!(nodes.last().unwrap().is_cancelled());
        assert!(nodes.iter().all(|n| n.is_cancelled()));
        assert!(root.children.lock().is_empty());
    }

    #[test]
    fn test_job_control_self_link_dedup_and_terminal_cancel_state() {
        let jc = Arc::new(JobControl::new());
        let child = Arc::new(JobControl::new());

        // Self-link is ignored and duplicate child links are deduplicated.
        jc.link_child(&jc);
        assert!(jc.children.lock().is_empty());
        jc.link_child(&child);
        jc.link_child(&child);
        jc.link_child(&child);
        assert_eq!(jc.children.lock().len(), 1);

        // Once cancelled, pause() and resume() leave paused=false and cancelled=true.
        jc.cancel();
        assert!(jc.is_cancelled());
        assert!(!jc.is_paused());
        assert!(child.is_cancelled());
        assert!(jc.children.lock().is_empty());

        jc.pause();
        assert!(jc.is_cancelled());
        assert!(!jc.is_paused());

        jc.resume();
        assert!(jc.is_cancelled());
        assert!(!jc.is_paused());
    }

    #[test]
    fn test_job_control_link_child_race_with_cancel_preserves_existing_children() {
        for _ in 0..16 {
            let parent = Arc::new(JobControl::new());
            let preexisting = Arc::new(JobControl::new());
            let late_child = Arc::new(JobControl::new());
            parent.link_child(&preexisting);

            // Hold children.lock() so link_child passes the initial !is_cancelled() check
            // and queues on the mutex before cancel() sets cancelled = true.
            let guard = parent.children.lock();
            let linker_ready = Arc::new(std::sync::Barrier::new(2));

            let parent_for_link = Arc::clone(&parent);
            let late_for_link = Arc::clone(&late_child);
            let ready_for_link = Arc::clone(&linker_ready);
            let linker = std::thread::spawn(move || {
                ready_for_link.wait();
                parent_for_link.link_child(&late_for_link);
            });

            linker_ready.wait();
            std::thread::sleep(Duration::from_millis(1));

            let parent_for_cancel = Arc::clone(&parent);
            let canceller = std::thread::spawn(move || {
                parent_for_cancel.cancel();
            });

            while !parent.is_cancelled() {
                std::thread::yield_now();
            }

            drop(guard);
            linker.join().expect("linker thread should not panic");
            canceller.join().expect("canceller thread should not panic");

            assert!(parent.is_cancelled());
            assert!(
                preexisting.is_cancelled(),
                "pre-existing linked child must not lose cancellation during concurrent link_child"
            );
            assert!(
                late_child.is_cancelled(),
                "concurrently linked child must observe parent cancellation"
            );
            assert!(
                parent.children.lock().is_empty(),
                "cancel must still drain all registered weak children"
            );
        }
    }
}
