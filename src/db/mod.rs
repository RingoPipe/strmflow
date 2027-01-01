mod accounts;
mod config;
mod dedupe;
mod drives;
mod nodes;
mod pool;
#[cfg(test)]
mod query_stats;
mod schema;
mod search;
mod tasks_logs;
mod wal;
mod workflows;

pub use accounts::{CleanupDeleteAccountsOutcome, ServiceAccountImportItem};
pub use drives::{
    ClearWatchChannelOutcome, ClearedWatchChannel, ClearedWatchTarget, DriveMetadataUpsert,
    DriveSettingsUpdate, DriveSettingsUpdateOutcome, DriveWatchSnapshot, WatchChannelCas,
};
pub use nodes::{
    CloudTransferDbBatch, IncrementalCommitSideEffects, IncrementalDeleteEvent,
    DEFAULT_SELF_UPLOAD_TTL_SECS,
};
#[cfg(test)]
pub use query_stats::DatabaseQueryStats;
pub(crate) use tasks_logs::EMBY_DELETE_APPROVAL_REASON_PREFIX;
pub use tasks_logs::{CrossDriveMoveStashRecord, OverviewCounts};
pub use wal::{BULK_WAL_CHECKPOINT_TIMEOUT, SQLITE_JOURNAL_SIZE_LIMIT_BYTES};
pub use workflows::WorkflowRecoveryReport;

use crate::models::*;
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use pool::{
    open_reader_connections, open_writer_connection, ActiveReaderGuard, ReadConnSource, ReaderPool,
    READER_POOL_SIZE,
};
#[cfg(test)]
use query_stats::QueryStatsInner;
use rusqlite::{Connection, InterruptHandle, OptionalExtension};
use std::ops::Deref;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{Notify, Semaphore};
#[cfg(test)]
use wal::SQLITE_WRITER_BUSY_TIMEOUT;

const SQLITE_IN_CHUNK_SIZE: usize = 500;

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

    fn ensure_parent_dir(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Ok(())
    }

    fn open_internal(path: &Path, initial_config_override: Option<&AppConfig>) -> Result<Self> {
        Self::ensure_parent_dir(path)?;
        let mut writer = open_writer_connection(path)?;
        let fts5_trigram_enabled = Self::migrate_on_conn(&mut writer)?;

        let initial_config = match initial_config_override {
            #[cfg(test)]
            Some(cfg) => Self::persist_config_on_conn(&writer, cfg)?,
            #[cfg(not(test))]
            Some(_) => unreachable!("initial_config_override is only used in tests"),
            None => Self::load_or_init_config_on_conn(&writer)?,
        };
        tasks_logs::refresh_pending_approval_metrics_on_conn(&writer);

        let reader_conns = open_reader_connections(path, READER_POOL_SIZE)?;

        let data_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| {
                crate::path_utils::canonicalize_clean(p)
                    .unwrap_or_else(|_| crate::path_utils::strip_windows_verbatim_prefix(p))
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
        let wait_start = Instant::now();
        let permit = self
            .inner
            .writer_sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow::anyhow!("SQLite writer semaphore closed"))?;
        if self.inner.writer_sem.is_closed() {
            anyhow::bail!("SQLite writer semaphore closed");
        }
        crate::metrics::record_sqlite_writer_wait(wait_start.elapsed());
        #[cfg(test)]
        self.inner
            .query_stats
            .blocking_write_calls
            .fetch_add(1, Ordering::Relaxed);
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
}

#[cfg(test)]
pub(super) mod test_helpers;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn ensure_parent_dir_handles_single_component_and_nested_paths() {
        Database::ensure_parent_dir(Path::new("local.db"))
            .expect("single-component relative path must not fail create_dir_all");

        let tmp = TempDir::new().expect("tempdir");
        let nested = tmp.path().join("a").join("b").join("strmflow.db");
        Database::ensure_parent_dir(&nested).expect("nested parent dir creation");
        assert!(nested.parent().is_some_and(Path::is_dir));
    }

    #[tokio::test]
    async fn run_blocking_write_rejects_closed_writer_semaphore_without_counting_call() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("closed_writer.db")).expect("open db");
        db.reset_query_stats();
        db.inner.writer_sem.close();

        let err = db
            .run_blocking_write(|_w| Ok(()))
            .await
            .expect_err("closed writer semaphore must fail");
        assert!(err.to_string().contains("semaphore closed"));
        assert_eq!(db.query_stats().blocking_write_calls, 0);
    }
}
