use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchReconcileReport {
    pub reregistered: usize,
    pub stopped: usize,
    pub failed: usize,
}

#[derive(Default)]
pub(in crate::engine) struct WatchReconcileLoopState {
    pub(super) running: bool,
    pub(super) pending: bool,
}

pub(super) struct WatchReconcileRunningGuard {
    state: Arc<Mutex<WatchReconcileLoopState>>,
    armed: bool,
}

impl WatchReconcileRunningGuard {
    pub(super) fn new(state: Arc<Mutex<WatchReconcileLoopState>>) -> Self {
        Self { state, armed: true }
    }

    pub(super) fn disarm(&mut self) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_watch_reconcile_running_guard_drop_behavior() {
        let state = Arc::new(Mutex::new(WatchReconcileLoopState {
            running: true,
            pending: true,
        }));

        // Dropping while armed clears both running and pending flags.
        {
            let _guard = WatchReconcileRunningGuard::new(Arc::clone(&state));
        }
        {
            let locked = state.lock();
            assert!(!locked.running);
            assert!(!locked.pending);
        }

        // Disarming before drop leaves caller-managed flags untouched.
        {
            let mut locked = state.lock();
            locked.running = true;
            locked.pending = true;
        }
        {
            let mut guard = WatchReconcileRunningGuard::new(Arc::clone(&state));
            guard.disarm();
        }
        let locked = state.lock();
        assert!(locked.running);
        assert!(locked.pending);
    }
}
