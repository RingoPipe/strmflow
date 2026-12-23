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
