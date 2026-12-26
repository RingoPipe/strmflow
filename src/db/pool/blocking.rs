use super::super::{BlockingReadDb, BlockingWriteDb, Database};
use super::{ReadConnGuard, ReadConnSource};
use anyhow::Result;
use rusqlite::{Connection, TransactionBehavior};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

impl Database {
    pub fn open_reader_connections(&self) -> usize {
        self.inner.readers.open_connection_count()
    }

    /// Stops accepting new async readers, waits for in-flight readers to finish within
    /// `timeout`, and drops all read-only `ReaderPool` connections so a subsequent
    /// shutdown `PRAGMA wal_checkpoint(TRUNCATE)` is not blocked by open reader handles.
    ///
    /// Safe to call more than once; returns `true` when all reader connections are closed.
    pub async fn drain_and_close_readers(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now().checked_add(timeout);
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
            if let Some(deadline) = deadline {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    break self.inner.active_async_readers.load(Ordering::SeqCst) == 0;
                }
                if tokio::time::timeout(remaining, notified).await.is_err() {
                    break self.inner.active_async_readers.load(Ordering::SeqCst) == 0;
                }
            } else {
                notified.await;
            }
        };

        let remaining = deadline
            .map(|d| d.saturating_duration_since(tokio::time::Instant::now()))
            .unwrap_or(timeout);
        let inner = Arc::clone(&self.inner);
        let pool_drained =
            tokio::task::spawn_blocking(move || inner.readers.close_and_drain(remaining))
                .await
                .unwrap_or(false);
        async_drained && pool_drained
    }
}

impl BlockingReadDb {
    pub(in crate::db) fn read_conn(&self) -> Result<ReadConnGuard<'_>> {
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
    pub(in crate::db) fn lock_writer(&self) -> parking_lot::MutexGuard<'_, Connection> {
        let wait_start = (!self.writer_permit_held).then(Instant::now);
        let guard = self.inner.writer.lock();
        if let Some(start) = wait_start {
            crate::metrics::record_sqlite_writer_wait(start.elapsed());
        }
        guard
    }

    pub(in crate::db) fn with_immediate_tx<T, F>(&self, f: F) -> Result<T>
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
