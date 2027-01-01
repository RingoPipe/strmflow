use anyhow::Result;
use parking_lot::{Condvar, Mutex};
use rusqlite::Connection;
use std::ops::{Deref, DerefMut};
use std::time::{Duration, Instant};

struct ReaderPoolState {
    conns: Vec<Connection>,
    closing: bool,
    checked_out: usize,
}

pub(in crate::db) struct ReaderPool {
    state: Mutex<ReaderPoolState>,
    available: Condvar,
    drained: Condvar,
}

impl ReaderPool {
    pub(in crate::db) fn new(conns: Vec<Connection>) -> Self {
        assert!(
            !conns.is_empty(),
            "ReaderPool requires at least one connection"
        );
        Self {
            state: Mutex::new(ReaderPoolState {
                conns,
                closing: false,
                checked_out: 0,
            }),
            available: Condvar::new(),
            drained: Condvar::new(),
        }
    }

    pub(in crate::db) fn acquire_with_metrics(
        &self,
        record_wait: bool,
        track_active: bool,
    ) -> Result<ReaderGuard<'_>> {
        let wait_start = record_wait.then(Instant::now);
        let mut guard = self.state.lock();
        let conn = loop {
            if guard.closing {
                anyhow::bail!("SQLite reader pool closed");
            }
            if let Some(conn) = guard.conns.pop() {
                break conn;
            }
            self.available.wait(&mut guard);
        };
        guard.checked_out += 1;
        drop(guard);
        if let Some(start) = wait_start {
            crate::metrics::record_sqlite_reader_wait(start.elapsed());
        }
        if track_active {
            crate::metrics::inc_sqlite_active_readers();
        }
        Ok(ReaderGuard {
            pool: self,
            conn: Some(conn),
            track_active,
        })
    }

    pub(in crate::db) fn close_and_drain(&self, wait_timeout: Duration) -> bool {
        let deadline = Instant::now().checked_add(wait_timeout);
        let idle_conns = {
            let mut guard = self.state.lock();
            guard.closing = true;
            self.available.notify_all();
            std::mem::take(&mut guard.conns)
        };
        // Drop idle read-only connections outside the pool mutex so SQLite releases
        // WAL/SHM read marks promptly without blocking returning readers.
        drop(idle_conns);

        let mut guard = self.state.lock();
        while guard.checked_out > 0 {
            if let Some(deadline) = deadline {
                if self.drained.wait_until(&mut guard, deadline).timed_out() {
                    break;
                }
            } else {
                self.drained.wait(&mut guard);
            }
        }
        guard.checked_out == 0
    }

    pub(in crate::db) fn open_connection_count(&self) -> usize {
        let guard = self.state.lock();
        guard.conns.len() + guard.checked_out
    }
}

pub(in crate::db) struct ReaderGuard<'a> {
    pool: &'a ReaderPool,
    conn: Option<Connection>,
    track_active: bool,
}

impl Deref for ReaderGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("reader connection present")
    }
}

impl DerefMut for ReaderGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.conn.as_mut().expect("reader connection present")
    }
}

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let closing_conn = {
                let mut guard = self.pool.state.lock();
                if guard.closing {
                    // Keep checked_out incremented until the SQLite connection is actually
                    // closed outside the mutex so close_and_drain cannot return early.
                    Some(conn)
                } else {
                    guard.checked_out = guard.checked_out.saturating_sub(1);
                    guard.conns.push(conn);
                    self.pool.available.notify_one();
                    None
                }
            };
            if let Some(conn) = closing_conn {
                drop(conn);
                let mut guard = self.pool.state.lock();
                guard.checked_out = guard.checked_out.saturating_sub(1);
                if guard.checked_out == 0 {
                    self.pool.drained.notify_all();
                }
            }
            if self.track_active {
                crate::metrics::dec_sqlite_active_readers();
            }
        }
    }
}
