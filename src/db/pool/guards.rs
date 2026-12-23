use super::super::DatabaseInner;
use super::reader_pool::ReaderGuard;
use rusqlite::Connection;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;

/// Holds an async reader semaphore permit and keeps `strmflow_sqlite_active_readers`
/// and `active_async_readers` in sync for the lifetime of an offloaded reader task
/// (even on panic or cancellation).
pub(in crate::db) struct ActiveReaderGuard {
    _permit: OwnedSemaphorePermit,
    inner: Arc<DatabaseInner>,
}

impl ActiveReaderGuard {
    pub(in crate::db) fn new(permit: OwnedSemaphorePermit, inner: Arc<DatabaseInner>) -> Self {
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
pub(in crate::db) enum ReadConnSource {
    ReaderPool { reader_permit_held: bool },
    WriterConn { writer_permit_held: bool },
}

pub(in crate::db) enum ReadConnGuard<'a> {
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
