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
        if let Err(err) = self.0.busy_timeout(SQLITE_WRITER_BUSY_TIMEOUT) {
            tracing::warn!(
                "Failed to restore SQLite writer busy_timeout after WAL checkpoint: {err}"
            );
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use std::time::Duration;
    use tempfile::TempDir;

    #[test]
    fn active_wal_checkpoint_guard_clears_matching_id_and_preserves_others() {
        let state = Mutex::new(Some(7u64));
        {
            let _guard = ActiveWalCheckpointGuard {
                state: &state,
                id: 7,
            };
            assert_eq!(*state.lock(), Some(7));
        }
        assert_eq!(*state.lock(), None);

        *state.lock() = Some(9);
        {
            let _stale_guard = ActiveWalCheckpointGuard {
                state: &state,
                id: 7,
            };
        }
        assert_eq!(*state.lock(), Some(9));

        *state.lock() = None;
        {
            let _empty_guard = ActiveWalCheckpointGuard {
                state: &state,
                id: 7,
            };
        }
        assert_eq!(*state.lock(), None);
    }

    #[test]
    fn restore_busy_timeout_guard_restores_writer_timeout_on_drop() {
        let conn = Connection::open_in_memory().expect("open in-memory sqlite");
        conn.busy_timeout(Duration::from_millis(0))
            .expect("zero busy_timeout");
        {
            let _restore = RestoreBusyTimeoutGuard(&conn);
            let before: i64 = conn
                .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
                .expect("query busy_timeout before drop");
            assert_eq!(before, 0);
        }
        let after: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .expect("query busy_timeout after drop");
        assert_eq!(after, SQLITE_WRITER_BUSY_TIMEOUT.as_millis() as i64);
    }

    #[test]
    fn cancel_wal_checkpoint_on_drop_respects_armed_and_disarmed_state() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("guards.db")).expect("open db");

        let cancelled_disarmed = Arc::new(AtomicBool::new(false));
        {
            let mut guard = CancelWalCheckpointOnDrop {
                inner: &db.inner,
                checkpoint_id: 11,
                cancelled: Arc::clone(&cancelled_disarmed),
                armed: true,
            };
            guard.disarm();
        }
        assert!(!cancelled_disarmed.load(Ordering::Acquire));

        let cancelled_armed = Arc::new(AtomicBool::new(false));
        *db.inner.wal_checkpoint_state.lock() = Some(12);
        {
            let _guard = CancelWalCheckpointOnDrop {
                inner: &db.inner,
                checkpoint_id: 12,
                cancelled: Arc::clone(&cancelled_armed),
                armed: true,
            };
        }
        assert!(cancelled_armed.load(Ordering::Acquire));
        *db.inner.wal_checkpoint_state.lock() = None;

        let cancelled_mismatch = Arc::new(AtomicBool::new(false));
        *db.inner.wal_checkpoint_state.lock() = Some(99);
        {
            let guard = CancelWalCheckpointOnDrop {
                inner: &db.inner,
                checkpoint_id: 13,
                cancelled: Arc::clone(&cancelled_mismatch),
                armed: false,
            };
            guard.cancel_now();
        }
        assert!(cancelled_mismatch.load(Ordering::Acquire));
        *db.inner.wal_checkpoint_state.lock() = None;
    }
}
