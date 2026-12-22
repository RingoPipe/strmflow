#![warn(clippy::too_many_lines)]

use super::{BlockingReadDb, BlockingWriteDb, Database, DatabaseInner};
use anyhow::{Context, Result};
use parking_lot::{Condvar, Mutex};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::OwnedSemaphorePermit;

pub(super) const READER_POOL_SIZE: usize = 6;

pub(super) fn open_writer_connection(path: &Path) -> Result<Connection> {
    let writer = Connection::open(path)
        .with_context(|| format!("Failed to open SQLite DB at {}", path.display()))?;
    writer.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA journal_size_limit = 67108864;
         PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA recursive_triggers = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(writer)
}

pub(super) fn open_reader_connections(path: &Path, count: usize) -> Result<Vec<Connection>> {
    let mut reader_conns = Vec::with_capacity(count);
    for _ in 0..count {
        let rconn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("Failed to open read-only SQLite DB at {}", path.display()))?;
        rconn.execute_batch(
            "PRAGMA query_only = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -16000;",
        )?;
        reader_conns.push(rconn);
    }
    Ok(reader_conns)
}

struct ReaderPoolState {
    conns: Vec<Connection>,
    closing: bool,
    checked_out: usize,
}

pub(super) struct ReaderPool {
    state: Mutex<ReaderPoolState>,
    available: Condvar,
    drained: Condvar,
}

impl ReaderPool {
    pub(super) fn new(conns: Vec<Connection>) -> Self {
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

    pub(super) fn acquire_with_metrics(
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

    pub(super) fn close_and_drain(&self, wait_timeout: std::time::Duration) -> bool {
        let deadline = Instant::now() + wait_timeout;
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
            if self.drained.wait_until(&mut guard, deadline).timed_out() {
                break;
            }
        }
        guard.checked_out == 0
    }

    pub(super) fn open_connection_count(&self) -> usize {
        let guard = self.state.lock();
        guard.conns.len() + guard.checked_out
    }
}

pub(super) struct ReaderGuard<'a> {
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
            let dropped_conn = {
                let mut guard = self.pool.state.lock();
                guard.checked_out = guard.checked_out.saturating_sub(1);
                if guard.closing {
                    if guard.checked_out == 0 {
                        self.pool.drained.notify_all();
                    }
                    Some(conn)
                } else {
                    guard.conns.push(conn);
                    self.pool.available.notify_one();
                    None
                }
            };
            drop(dropped_conn);
            if self.track_active {
                crate::metrics::dec_sqlite_active_readers();
            }
        }
    }
}

/// Holds an async reader semaphore permit and keeps `strmflow_sqlite_active_readers`
/// and `active_async_readers` in sync for the lifetime of an offloaded reader task
/// (even on panic or cancellation).
pub(super) struct ActiveReaderGuard {
    _permit: OwnedSemaphorePermit,
    inner: Arc<DatabaseInner>,
}

impl ActiveReaderGuard {
    pub(super) fn new(permit: OwnedSemaphorePermit, inner: Arc<DatabaseInner>) -> Self {
        inner.active_async_readers.fetch_add(1, Ordering::SeqCst);
        crate::metrics::inc_sqlite_active_readers();
        Self {
            _permit: permit,
            inner,
        }
    }
}

impl Drop for ActiveReaderGuard {
    fn drop(&mut self) {
        if self
            .inner
            .active_async_readers
            .fetch_sub(1, Ordering::SeqCst)
            == 1
        {
            self.inner.async_readers_drained.notify_waiters();
        }
        crate::metrics::dec_sqlite_active_readers();
    }
}

#[derive(Clone, Copy)]
pub(super) enum ReadConnSource {
    ReaderPool { reader_permit_held: bool },
    WriterConn { writer_permit_held: bool },
}

pub(super) enum ReadConnGuard<'a> {
    Reader(ReaderGuard<'a>),
    Writer(parking_lot::MutexGuard<'a, Connection>),
}

impl Deref for ReadConnGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        match self {
            ReadConnGuard::Reader(g) => g,
            ReadConnGuard::Writer(g) => g,
        }
    }
}

impl DerefMut for ReadConnGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            ReadConnGuard::Reader(g) => g,
            ReadConnGuard::Writer(g) => g,
        }
    }
}

impl Database {
    pub fn open_reader_connections(&self) -> usize {
        self.inner.readers.open_connection_count()
    }

    /// Stops accepting new async readers, waits for in-flight readers to finish within
    /// `timeout`, and drops all read-only `ReaderPool` connections so a subsequent
    /// shutdown `PRAGMA wal_checkpoint(TRUNCATE)` is not blocked by open reader handles.
    ///
    /// Safe to call more than once; returns `true` when all reader connections are closed.
    pub async fn drain_and_close_readers(&self, timeout: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        // Close reader_sem first so queued and future async readers fail immediately
        // without ever entering spawn_blocking.
        self.inner.reader_sem.close();

        let async_drained = loop {
            let notified = self.inner.async_readers_drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.inner.active_async_readers.load(Ordering::SeqCst) == 0 {
                break true;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break self.inner.active_async_readers.load(Ordering::SeqCst) == 0;
            }
            if tokio::time::timeout(remaining, notified).await.is_err() {
                break self.inner.active_async_readers.load(Ordering::SeqCst) == 0;
            }
        };

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let inner = Arc::clone(&self.inner);
        let pool_drained =
            tokio::task::spawn_blocking(move || inner.readers.close_and_drain(remaining))
                .await
                .unwrap_or(false);
        async_drained && pool_drained
    }
}

impl BlockingReadDb {
    pub(super) fn read_conn(&self) -> Result<ReadConnGuard<'_>> {
        match self.source {
            ReadConnSource::ReaderPool { reader_permit_held } => Ok(ReadConnGuard::Reader(
                self.inner
                    .readers
                    .acquire_with_metrics(!reader_permit_held, !reader_permit_held)?,
            )),
            ReadConnSource::WriterConn { writer_permit_held } => {
                let wait_start = (!writer_permit_held).then(Instant::now);
                let guard = self.inner.writer.lock();
                if let Some(start) = wait_start {
                    crate::metrics::record_sqlite_writer_wait(start.elapsed());
                }
                Ok(ReadConnGuard::Writer(guard))
            }
        }
    }
}

impl BlockingWriteDb {
    pub(super) fn lock_writer(&self) -> parking_lot::MutexGuard<'_, Connection> {
        let wait_start = (!self.writer_permit_held).then(Instant::now);
        let guard = self.inner.writer.lock();
        if let Some(start) = wait_start {
            crate::metrics::record_sqlite_writer_wait(start.elapsed());
        }
        guard
    }

    pub(super) fn with_immediate_tx<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T>,
    {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }
}
