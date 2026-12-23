use super::super::DatabaseInner;
use super::SQLITE_WRITER_BUSY_TIMEOUT;
use parking_lot::Mutex;
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(super) struct ActiveWalCheckpointGuard<'a> {
    pub(super) state: &'a Mutex<Option<u64>>,
    pub(super) id: u64,
}

impl Drop for ActiveWalCheckpointGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.state.lock();
        if *guard == Some(self.id) {
            *guard = None;
        }
    }
}

pub(super) struct RestoreBusyTimeoutGuard<'a>(pub(super) &'a Connection);

impl Drop for RestoreBusyTimeoutGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.busy_timeout(SQLITE_WRITER_BUSY_TIMEOUT);
    }
}

pub(super) struct CancelWalCheckpointOnDrop<'a> {
    pub(super) inner: &'a DatabaseInner,
    pub(super) checkpoint_id: u64,
    pub(super) cancelled: Arc<AtomicBool>,
    pub(super) armed: bool,
}

impl CancelWalCheckpointOnDrop<'_> {
    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }

    pub(super) fn cancel_now(&self) {
        self.cancelled.store(true, Ordering::Release);
        let state = self.inner.wal_checkpoint_state.lock();
        if *state == Some(self.checkpoint_id) {
            self.inner.writer_interrupt.interrupt();
        }
    }
}

impl Drop for CancelWalCheckpointOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.cancel_now();
        }
    }
}
