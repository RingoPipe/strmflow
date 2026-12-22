mod accounts;
mod config;
mod dedupe;
mod drives;
mod nodes;
mod schema;
mod search;
mod tasks_logs;
mod workflows;

pub use accounts::{CleanupDeleteAccountsOutcome, ServiceAccountImportItem};
pub use drives::{
    ClearWatchChannelOutcome, ClearedWatchChannel, ClearedWatchTarget, DriveMetadataUpsert,
    DriveSettingsUpdate, DriveSettingsUpdateOutcome, WatchChannelCas,
};
pub use nodes::{
    CloudTransferDbBatch, IncrementalCommitSideEffects, IncrementalDeleteEvent,
    DEFAULT_SELF_UPLOAD_TTL_SECS,
};
pub use tasks_logs::OverviewCounts;
pub(crate) use tasks_logs::EMBY_DELETE_APPROVAL_REASON_PREFIX;
pub use workflows::WorkflowRecoveryReport;

pub const SQLITE_JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
pub const BULK_WAL_CHECKPOINT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

use crate::models::*;
use anyhow::{Context, Result};
use parking_lot::{Condvar, Mutex, RwLock};
use rusqlite::{Connection, InterruptHandle, OpenFlags, OptionalExtension, TransactionBehavior};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

const READER_POOL_SIZE: usize = 6;
const SQLITE_IN_CHUNK_SIZE: usize = 500;
const SQLITE_WRITER_BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(5000);
const WAL_CHECKPOINT_INTERRUPT_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

/// Deserializes a JSON payload stored in one of the JSON-backed SQLite tables.
/// Logs a structured warning (without raw JSON or secret fields) and increments
/// `strmflow_db_json_deserialize_errors_total` on failure, returning `None`.
pub(super) fn deserialize_json_row<T: serde::de::DeserializeOwned>(
    table: &'static str,
    row_id: &str,
    raw_json: &str,
) -> Option<T> {
    match serde_json::from_str::<T>(raw_json) {
        Ok(val) => Some(val),
        Err(err) => {
            tracing::warn!(
                table = table,
                row_id = row_id,
                error = %err,
                "Failed to deserialize JSON row from SQLite table"
            );
            crate::metrics::record_db_json_deserialize_error(table);
            None
        }
    }
}

/// Deserializes a JSON payload for operations that must fail instead of skipping or
/// deleting an unreadable row. Logs a structured warning and increments
/// `strmflow_db_json_deserialize_errors_total` before returning the error.
pub(super) fn deserialize_json_row_strict<T: serde::de::DeserializeOwned>(
    table: &'static str,
    row_id: &str,
    raw_json: &str,
) -> Result<T> {
    match serde_json::from_str::<T>(raw_json) {
        Ok(val) => Ok(val),
        Err(err) => {
            tracing::warn!(
                table = table,
                row_id = row_id,
                error = %err,
                "Failed to deserialize JSON row from SQLite table"
            );
            crate::metrics::record_db_json_deserialize_error(table);
            Err(anyhow::anyhow!(
                "Failed to deserialize JSON row '{}' in table '{}': {}",
                row_id,
                table,
                err
            ))
        }
    }
}

#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseQueryStats {
    pub get_drive_calls: usize,
    pub list_drives_calls: usize,
    pub get_pool_calls: usize,
    pub get_account_calls: usize,
    pub get_accounts_by_ids_calls: usize,
    pub get_node_calls: usize,
    pub get_nodes_with_paths_batch_calls: usize,
    pub list_direct_children_alive_calls: usize,
    pub list_active_descendants_for_dirs_calls: usize,
    pub upsert_node_calls: usize,
    pub upsert_nodes_batch_calls: usize,
    pub commit_cloud_transfer_batch_calls: usize,
    pub blocking_write_calls: usize,
}

#[cfg(test)]
#[derive(Default)]
struct QueryStatsInner {
    get_drive_calls: AtomicUsize,
    list_drives_calls: AtomicUsize,
    get_pool_calls: AtomicUsize,
    get_account_calls: AtomicUsize,
    get_accounts_by_ids_calls: AtomicUsize,
    get_node_calls: AtomicUsize,
    get_nodes_with_paths_batch_calls: AtomicUsize,
    list_direct_children_alive_calls: AtomicUsize,
    list_active_descendants_for_dirs_calls: AtomicUsize,
    upsert_node_calls: AtomicUsize,
    upsert_nodes_batch_calls: AtomicUsize,
    commit_cloud_transfer_batch_calls: AtomicUsize,
    blocking_write_calls: AtomicUsize,
}

struct ReaderPoolState {
    conns: Vec<Connection>,
    closing: bool,
    checked_out: usize,
}

struct ReaderPool {
    state: Mutex<ReaderPoolState>,
    available: Condvar,
    drained: Condvar,
}

impl ReaderPool {
    fn new(conns: Vec<Connection>) -> Self {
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

    fn acquire_with_metrics(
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

    fn close_and_drain(&self, wait_timeout: std::time::Duration) -> bool {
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

    fn open_connection_count(&self) -> usize {
        let guard = self.state.lock();
        guard.conns.len() + guard.checked_out
    }
}

struct ReaderGuard<'a> {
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
struct ActiveReaderGuard {
    _permit: OwnedSemaphorePermit,
    inner: Arc<DatabaseInner>,
}

impl ActiveReaderGuard {
    fn new(permit: OwnedSemaphorePermit, inner: Arc<DatabaseInner>) -> Self {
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

struct ActiveWalCheckpointGuard<'a> {
    state: &'a Mutex<Option<u64>>,
    id: u64,
}

impl Drop for ActiveWalCheckpointGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.state.lock();
        if *guard == Some(self.id) {
            *guard = None;
        }
    }
}

struct RestoreBusyTimeoutGuard<'a>(&'a Connection);

impl Drop for RestoreBusyTimeoutGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.busy_timeout(SQLITE_WRITER_BUSY_TIMEOUT);
    }
}

struct CancelWalCheckpointOnDrop<'a> {
    inner: &'a DatabaseInner,
    checkpoint_id: u64,
    cancelled: Arc<AtomicBool>,
    armed: bool,
}

impl CancelWalCheckpointOnDrop<'_> {
    fn disarm(&mut self) {
        self.armed = false;
    }

    fn cancel_now(&self) {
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

struct DatabaseInner {
    writer: Mutex<Connection>,
    writer_interrupt: InterruptHandle,
    wal_checkpoint_seq: AtomicU64,
    wal_checkpoint_state: Mutex<Option<u64>>,
    readers: ReaderPool,
    reader_sem: Arc<Semaphore>,
    active_async_readers: AtomicUsize,
    async_readers_drained: Notify,
    writer_sem: Arc<Semaphore>,
    config_cache: RwLock<std::result::Result<AppConfig, String>>,
    db_path: PathBuf,
    data_dir: Option<PathBuf>,
    fts5_trigram_enabled: bool,
    #[cfg(test)]
    query_stats: QueryStatsInner,
}

#[derive(Clone, Copy)]
enum ReadConnSource {
    ReaderPool { reader_permit_held: bool },
    WriterConn { writer_permit_held: bool },
}

enum ReadConnGuard<'a> {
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

/// Restricted read-only synchronous SQLite handle accessible only inside
/// `Database::run_blocking` closures (and `#[cfg(test)]`).
///
/// Keeping write methods exclusively on `BlockingWriteDb` ensures the compiler rejects
/// accidental writes inside read-only `run_blocking` closures (which only hold a reader permit).
pub struct BlockingReadDb {
    inner: Arc<DatabaseInner>,
    source: ReadConnSource,
}

/// Restricted read-write synchronous SQLite handle accessible only inside
/// `Database::run_blocking_write` closures (and `#[cfg(test)]`).
///
/// Derefs to `BlockingReadDb` so write closures can read through the owned writer connection
/// without parking on `ReaderPool` or inflating `strmflow_sqlite_active_readers`.
pub struct BlockingWriteDb {
    read: BlockingReadDb,
    writer_permit_held: bool,
}

impl Deref for BlockingWriteDb {
    type Target = BlockingReadDb;

    fn deref(&self) -> &Self::Target {
        &self.read
    }
}

#[cfg(test)]
impl Clone for BlockingReadDb {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            source: ReadConnSource::ReaderPool {
                reader_permit_held: false,
            },
        }
    }
}

#[cfg(test)]
impl Clone for BlockingWriteDb {
    fn clone(&self) -> Self {
        Self {
            read: self.read.clone(),
            writer_permit_held: false,
        }
    }
}

#[derive(Clone)]
pub struct Database {
    inner: Arc<DatabaseInner>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_internal(path, None)
    }

    #[cfg(test)]
    pub(crate) fn open_with_config(path: &Path, cfg: &AppConfig) -> Result<Self> {
        Self::open_internal(path, Some(cfg))
    }

    fn open_internal(path: &Path, initial_config_override: Option<&AppConfig>) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut writer = Connection::open(path)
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

        let fts5_trigram_enabled = Self::migrate_on_conn(&mut writer)?;

        let initial_config = match initial_config_override {
            #[cfg(test)]
            Some(cfg) => Self::persist_config_on_conn(&writer, cfg)?,
            #[cfg(not(test))]
            Some(_) => unreachable!("initial_config_override is only used in tests"),
            None => Self::load_or_init_config_on_conn(&writer)?,
        };
        tasks_logs::refresh_pending_approval_metrics_on_conn(&writer);

        let mut reader_conns = Vec::with_capacity(READER_POOL_SIZE);
        for _ in 0..READER_POOL_SIZE {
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

        let data_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| {
                crate::filemanager::canonicalize_clean(p)
                    .unwrap_or_else(|_| crate::filemanager::strip_windows_verbatim_prefix(p))
            });

        let writer_interrupt = writer.get_interrupt_handle();

        Ok(Self {
            inner: Arc::new(DatabaseInner {
                writer: Mutex::new(writer),
                writer_interrupt,
                wal_checkpoint_seq: AtomicU64::new(1),
                wal_checkpoint_state: Mutex::new(None),
                readers: ReaderPool::new(reader_conns),
                reader_sem: Arc::new(Semaphore::new(READER_POOL_SIZE)),
                active_async_readers: AtomicUsize::new(0),
                async_readers_drained: Notify::new(),
                writer_sem: Arc::new(Semaphore::new(1)),
                config_cache: RwLock::new(Ok(initial_config)),
                db_path: path.to_path_buf(),
                data_dir,
                fts5_trigram_enabled,
                #[cfg(test)]
                query_stats: QueryStatsInner::default(),
            }),
        })
    }

    #[cfg(test)]
    pub fn blocking(&self) -> BlockingWriteDb {
        BlockingWriteDb {
            read: BlockingReadDb {
                inner: Arc::clone(&self.inner),
                source: ReadConnSource::ReaderPool {
                    reader_permit_held: false,
                },
            },
            writer_permit_held: false,
        }
    }

    #[cfg(test)]
    pub fn reset_query_stats(&self) {
        self.inner
            .query_stats
            .get_drive_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_drives_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_pool_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_account_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_accounts_by_ids_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_node_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_nodes_with_paths_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_direct_children_alive_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_active_descendants_for_dirs_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .upsert_node_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .upsert_nodes_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .commit_cloud_transfer_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .blocking_write_calls
            .store(0, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn query_stats(&self) -> DatabaseQueryStats {
        DatabaseQueryStats {
            get_drive_calls: self
                .inner
                .query_stats
                .get_drive_calls
                .load(Ordering::Relaxed),
            list_drives_calls: self
                .inner
                .query_stats
                .list_drives_calls
                .load(Ordering::Relaxed),
            get_pool_calls: self
                .inner
                .query_stats
                .get_pool_calls
                .load(Ordering::Relaxed),
            get_account_calls: self
                .inner
                .query_stats
                .get_account_calls
                .load(Ordering::Relaxed),
            get_accounts_by_ids_calls: self
                .inner
                .query_stats
                .get_accounts_by_ids_calls
                .load(Ordering::Relaxed),
            get_node_calls: self
                .inner
                .query_stats
                .get_node_calls
                .load(Ordering::Relaxed),
            get_nodes_with_paths_batch_calls: self
                .inner
                .query_stats
                .get_nodes_with_paths_batch_calls
                .load(Ordering::Relaxed),
            list_direct_children_alive_calls: self
                .inner
                .query_stats
                .list_direct_children_alive_calls
                .load(Ordering::Relaxed),
            list_active_descendants_for_dirs_calls: self
                .inner
                .query_stats
                .list_active_descendants_for_dirs_calls
                .load(Ordering::Relaxed),
            upsert_node_calls: self
                .inner
                .query_stats
                .upsert_node_calls
                .load(Ordering::Relaxed),
            upsert_nodes_batch_calls: self
                .inner
                .query_stats
                .upsert_nodes_batch_calls
                .load(Ordering::Relaxed),
            commit_cloud_transfer_batch_calls: self
                .inner
                .query_stats
                .commit_cloud_transfer_batch_calls
                .load(Ordering::Relaxed),
            blocking_write_calls: self
                .inner
                .query_stats
                .blocking_write_calls
                .load(Ordering::Relaxed),
        }
    }

    #[cfg(test)]
    pub fn lock_writer_raw(&self) -> parking_lot::MutexGuard<'_, Connection> {
        self.inner.writer.lock()
    }

    #[cfg(test)]
    pub fn reader_available_permits(&self) -> usize {
        self.inner.reader_sem.available_permits()
    }

    #[cfg(test)]
    pub fn writer_available_permits(&self) -> usize {
        self.inner.writer_sem.available_permits()
    }

    pub fn open_reader_connections(&self) -> usize {
        self.inner.readers.open_connection_count()
    }

    fn wal_path(&self) -> PathBuf {
        let mut wal_os = self.inner.db_path.as_os_str().to_os_string();
        wal_os.push("-wal");
        PathBuf::from(wal_os)
    }

    /// Returns the current SQLite WAL file size in bytes using a synchronous filesystem stat.
    pub fn wal_size_bytes(&self) -> u64 {
        std::fs::metadata(self.wal_path())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Returns the current SQLite WAL file size in bytes without blocking Tokio worker threads.
    pub async fn wal_size_bytes_async(&self) -> u64 {
        tokio::fs::metadata(self.wal_path())
            .await
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.inner.data_dir.as_deref()
    }

    pub fn raw_data_dir(&self) -> Option<&Path> {
        self.inner
            .db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
    }

    /// Sanitizes a single Google Drive folder/file name segment for safe local filesystem paths:
    /// - Maps literal half-width `/` to full-width `／` (U+FF0F), matching Rclone's standard encoding
    /// - Maps literal `\` to full-width `＼` (U+FF3C) to neutralize backslash path separators
    /// - Strips NUL bytes and control characters
    /// - Neutralizes reserved/empty segments (`.`, `..`, empty) so no segment can traverse parents
    pub fn sanitize_drive_segment(name: &str) -> String {
        let mut out = String::with_capacity(name.len());
        for ch in name.chars() {
            match ch {
                '/' => out.push('\u{FF0F}'),
                '\\' => out.push('\u{FF3C}'),
                c if c == '\0' || c.is_control() => {}
                c => out.push(c),
            }
        }
        match out.as_str() {
            "" => "_".to_string(),
            "." => "\u{FF0E}".to_string(),
            ".." => "\u{FF0E}\u{FF0E}".to_string(),
            _ => out,
        }
    }

    /// Acquires an async reader semaphore permit before dispatching a batched read closure
    /// to Tokio's blocking thread pool so Tokio worker threads never park on SQLite locks.
    pub async fn run_blocking<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(BlockingReadDb) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let wait_start = Instant::now();
        let permit = self
            .inner
            .reader_sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow::anyhow!("SQLite reader semaphore closed"))?;
        crate::metrics::record_sqlite_reader_wait(wait_start.elapsed());
        let active_guard = ActiveReaderGuard::new(permit, Arc::clone(&self.inner));
        if self.inner.reader_sem.is_closed() {
            anyhow::bail!("SQLite reader semaphore closed");
        }
        let db = BlockingReadDb {
            inner: Arc::clone(&self.inner),
            source: ReadConnSource::ReaderPool {
                reader_permit_held: true,
            },
        };
        tokio::task::spawn_blocking(move || {
            let _guard = active_guard;
            f(db)
        })
        .await
        .map_err(|e| anyhow::anyhow!("Database blocking task failed: {}", e))?
    }

    /// Acquires the single async writer semaphore permit before dispatching a write (or
    /// mixed read/write) closure to Tokio's blocking thread pool so contending writers
    /// suspend asynchronously without occupying extra blocking threads.
    pub async fn run_blocking_write<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(BlockingWriteDb) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        #[cfg(test)]
        self.inner
            .query_stats
            .blocking_write_calls
            .fetch_add(1, Ordering::Relaxed);
        let wait_start = Instant::now();
        let permit = self
            .inner
            .writer_sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow::anyhow!("SQLite writer semaphore closed"))?;
        crate::metrics::record_sqlite_writer_wait(wait_start.elapsed());
        let db = BlockingWriteDb {
            read: BlockingReadDb {
                inner: Arc::clone(&self.inner),
                source: ReadConnSource::WriterConn {
                    writer_permit_held: true,
                },
            },
            writer_permit_held: true,
        };
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            f(db)
        })
        .await
        .map_err(|e| anyhow::anyhow!("Database blocking write task failed: {}", e))?
    }

    pub async fn health_check(&self) -> Result<()> {
        self.run_blocking(|db| db.health_check()).await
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

    pub async fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        self.run_blocking_write(|db| db.checkpoint_wal()).await
    }

    pub async fn checkpoint_wal_with_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> Result<(i64, i64, i64)> {
        let deadline = tokio::time::Instant::now() + timeout;
        let wait_start = Instant::now();
        let permit = match tokio::time::timeout(
            timeout,
            self.inner.writer_sem.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => anyhow::bail!("SQLite writer semaphore closed"),
            Err(_) => {
                anyhow::bail!("SQLite WAL checkpoint timed out after {:?}", timeout);
            }
        };
        crate::metrics::record_sqlite_writer_wait(wait_start.elapsed());
        #[cfg(test)]
        self.inner
            .query_stats
            .blocking_write_calls
            .fetch_add(1, Ordering::Relaxed);

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            drop(permit);
            anyhow::bail!("SQLite WAL checkpoint timed out after {:?}", timeout);
        }

        // Keep SQLite's busy-retry budget strictly shorter than the async timeout so
        // contended checkpoints unwind and release writer_sem before timeout expiry.
        let busy_budget = if remaining > std::time::Duration::from_millis(20) {
            remaining.saturating_sub(std::time::Duration::from_millis(10))
        } else {
            (remaining / 2).max(std::time::Duration::from_millis(1))
        };

        let checkpoint_id = self
            .inner
            .wal_checkpoint_seq
            .fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_worker = Arc::clone(&cancelled);
        let mut cancel_guard = CancelWalCheckpointOnDrop {
            inner: &self.inner,
            checkpoint_id,
            cancelled: Arc::clone(&cancelled),
            armed: true,
        };
        let db = BlockingWriteDb {
            read: BlockingReadDb {
                inner: Arc::clone(&self.inner),
                source: ReadConnSource::WriterConn {
                    writer_permit_held: true,
                },
            },
            writer_permit_held: true,
        };

        let mut join_handle = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if cancelled_worker.load(Ordering::Acquire) {
                anyhow::bail!("SQLite WAL checkpoint cancelled before execution");
            }
            let mut conn = db.lock_writer();
            {
                let mut state = db.read.inner.wal_checkpoint_state.lock();
                if cancelled_worker.load(Ordering::Acquire) {
                    anyhow::bail!("SQLite WAL checkpoint cancelled before execution");
                }
                *state = Some(checkpoint_id);
            }
            let _active_guard = ActiveWalCheckpointGuard {
                state: &db.read.inner.wal_checkpoint_state,
                id: checkpoint_id,
            };
            // SQLite's default busy_timeout handler does not check sqlite3_interrupt
            // while waiting on WAL read-mark locks, so install a bounded, cancellable
            // handler that exits before the async timeout and restores busy_timeout on drop.
            let busy_deadline = Instant::now() + busy_budget;
            let busy_timed_out = Arc::new(AtomicBool::new(false));
            let busy_timed_out_cb = Arc::clone(&busy_timed_out);
            let cancelled_busy = Arc::clone(&cancelled_worker);
            let _ = conn.busy_handler(Some(move |tries: i32| {
                if cancelled_busy.load(Ordering::Acquire) {
                    return false;
                }
                let left = busy_deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    busy_timed_out_cb.store(true, Ordering::Release);
                    return false;
                }
                let step_ms: u64 = match tries {
                    0 => 1,
                    1 => 2,
                    2 => 5,
                    3 => 10,
                    _ => 20,
                };
                std::thread::sleep(std::time::Duration::from_millis(step_ms).min(left));
                if cancelled_busy.load(Ordering::Acquire) {
                    return false;
                }
                if Instant::now() >= busy_deadline {
                    busy_timed_out_cb.store(true, Ordering::Release);
                    return false;
                }
                true
            }));
            let _restore_busy_timeout = RestoreBusyTimeoutGuard(&conn);
            let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
                conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
            if busy != 0
                && (busy_timed_out.load(Ordering::Acquire)
                    || cancelled_worker.load(Ordering::Acquire))
            {
                anyhow::bail!("SQLite WAL checkpoint timed out after {:?}", timeout);
            }
            Ok((busy, log_frames, checkpointed_frames))
        });

        match tokio::time::timeout(remaining, &mut join_handle).await {
            Ok(join_res) => {
                cancel_guard.disarm();
                join_res
                    .map_err(|e| anyhow::anyhow!("Database blocking write task failed: {}", e))?
            }
            Err(_) => {
                cancel_guard.cancel_now();
                cancel_guard.disarm();
                // Wait briefly for the interrupted blocking task to unwind so writer_sem
                // and SQLite WAL/SHM handles release promptly before returning.
                if tokio::time::timeout(WAL_CHECKPOINT_INTERRUPT_GRACE, &mut join_handle)
                    .await
                    .is_err()
                {
                    tracing::warn!(
                        "Interrupted SQLite WAL checkpoint task did not exit within {:?}",
                        WAL_CHECKPOINT_INTERRUPT_GRACE
                    );
                }
                anyhow::bail!("SQLite WAL checkpoint timed out after {:?}", timeout)
            }
        }
    }

    pub async fn checkpoint_wal_best_effort(
        &self,
        reason: &str,
        timeout: std::time::Duration,
    ) -> bool {
        match self.checkpoint_wal_with_timeout(timeout).await {
            Ok((busy, log_frames, checkpointed_frames)) => {
                if busy != 0 {
                    tracing::debug!(
                        "SQLite WAL checkpoint ({}) busy={} (log_frames={}, checkpointed_frames={}); will retry later",
                        reason,
                        busy,
                        log_frames,
                        checkpointed_frames
                    );
                    false
                } else {
                    tracing::debug!(
                        "SQLite WAL checkpoint ({}) complete (log_frames={}, checkpointed_frames={})",
                        reason,
                        log_frames,
                        checkpointed_frames
                    );
                    true
                }
            }
            Err(err) => {
                tracing::warn!("SQLite WAL checkpoint ({}) failed: {}", reason, err);
                false
            }
        }
    }
}

impl BlockingReadDb {
    pub fn health_check(&self) -> Result<()> {
        let conn = self.read_conn()?;
        let val: i64 = conn.query_row("SELECT 1", [], |r| r.get(0))?;
        if val != 1 {
            anyhow::bail!("unexpected SQLite health check result: {}", val);
        }
        let _: Option<i64> = conn
            .query_row("SELECT 1 FROM app_kv LIMIT 1", [], |r| r.get(0))
            .optional()?;
        Ok(())
    }

    fn read_conn(&self) -> Result<ReadConnGuard<'_>> {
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
    pub fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        let conn = self.lock_writer();
        let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok((busy, log_frames, checkpointed_frames))
    }

    fn lock_writer(&self) -> parking_lot::MutexGuard<'_, Connection> {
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

#[cfg(test)]
pub(super) mod test_helpers;
#[cfg(test)]
mod tests;
