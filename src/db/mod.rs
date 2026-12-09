mod accounts;
mod config;
mod drives;
mod nodes;
mod schema;
mod search_dedupe;
mod tasks_logs;
mod workflows;

pub use accounts::ServiceAccountImportItem;

use crate::models::*;
use anyhow::{Context, Result};
use parking_lot::{Condvar, Mutex, RwLock};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::ops::Deref;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const READER_POOL_SIZE: usize = 6;
const SQLITE_IN_CHUNK_SIZE: usize = 500;

#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseQueryStats {
    pub get_drive_calls: usize,
    pub list_drives_calls: usize,
    pub get_pool_calls: usize,
    pub get_account_calls: usize,
    pub get_accounts_by_ids_calls: usize,
}

#[cfg(test)]
#[derive(Default)]
struct QueryStatsInner {
    get_drive_calls: AtomicUsize,
    list_drives_calls: AtomicUsize,
    get_pool_calls: AtomicUsize,
    get_account_calls: AtomicUsize,
    get_accounts_by_ids_calls: AtomicUsize,
}

struct ReaderPool {
    conns: Mutex<Vec<Connection>>,
    available: Condvar,
}

impl ReaderPool {
    fn new(conns: Vec<Connection>) -> Self {
        assert!(
            !conns.is_empty(),
            "ReaderPool requires at least one connection"
        );
        Self {
            conns: Mutex::new(conns),
            available: Condvar::new(),
        }
    }

    fn acquire_with_metrics(&self, record_wait: bool, track_active: bool) -> ReaderGuard<'_> {
        let wait_start = record_wait.then(Instant::now);
        let mut guard = self.conns.lock();
        while guard.is_empty() {
            self.available.wait(&mut guard);
        }
        let conn = guard.pop().expect("reader pool non-empty after wait");
        if let Some(start) = wait_start {
            crate::metrics::record_sqlite_reader_wait(start.elapsed());
        }
        if track_active {
            crate::metrics::inc_sqlite_active_readers();
        }
        ReaderGuard {
            pool: self,
            conn: Some(conn),
            track_active,
        }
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

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let mut guard = self.pool.conns.lock();
            guard.push(conn);
            self.pool.available.notify_one();
            if self.track_active {
                crate::metrics::dec_sqlite_active_readers();
            }
        }
    }
}

/// Holds an async reader semaphore permit and keeps `strmflow_sqlite_active_readers`
/// in sync for the lifetime of an offloaded reader task (even on panic or cancellation).
struct ActiveReaderGuard {
    _permit: OwnedSemaphorePermit,
}

impl ActiveReaderGuard {
    fn new(permit: OwnedSemaphorePermit) -> Self {
        crate::metrics::inc_sqlite_active_readers();
        Self { _permit: permit }
    }
}

impl Drop for ActiveReaderGuard {
    fn drop(&mut self) {
        crate::metrics::dec_sqlite_active_readers();
    }
}

struct DatabaseInner {
    writer: Mutex<Connection>,
    readers: ReaderPool,
    reader_sem: Arc<Semaphore>,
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
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let writer = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite DB at {}", path.display()))?;
        writer.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA recursive_triggers = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -32000;
             PRAGMA busy_timeout = 5000;",
        )?;

        let fts5_trigram_enabled = Self::migrate_on_conn(&writer)?;

        let initial_config = Self::load_or_init_config_on_conn(&writer)?;
        let initial_pending_approvals: i64 = writer
            .query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))
            .unwrap_or(0);
        crate::metrics::set_pending_approval_batches(initial_pending_approvals.max(0) as usize);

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

        Ok(Self {
            inner: Arc::new(DatabaseInner {
                writer: Mutex::new(writer),
                readers: ReaderPool::new(reader_conns),
                reader_sem: Arc::new(Semaphore::new(READER_POOL_SIZE)),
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

    /// Returns the current SQLite WAL file size in bytes using a non-blocking filesystem stat.
    pub fn wal_size_bytes(&self) -> u64 {
        let mut wal_os = self.inner.db_path.as_os_str().to_os_string();
        wal_os.push("-wal");
        std::fs::metadata(PathBuf::from(wal_os))
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.inner.data_dir.as_deref()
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
        let active_guard = ActiveReaderGuard::new(permit);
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

    pub async fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        self.run_blocking_write(|db| db.checkpoint_wal()).await
    }
}

impl BlockingReadDb {
    pub fn health_check(&self) -> Result<()> {
        let conn = self.read_conn();
        let val: i64 = conn.query_row("SELECT 1", [], |r| r.get(0))?;
        if val != 1 {
            anyhow::bail!("unexpected SQLite health check result: {}", val);
        }
        let _: Option<i64> = conn
            .query_row("SELECT 1 FROM app_kv LIMIT 1", [], |r| r.get(0))
            .optional()?;
        Ok(())
    }

    fn read_conn(&self) -> ReadConnGuard<'_> {
        match self.source {
            ReadConnSource::ReaderPool { reader_permit_held } => ReadConnGuard::Reader(
                self.inner
                    .readers
                    .acquire_with_metrics(!reader_permit_held, !reader_permit_held),
            ),
            ReadConnSource::WriterConn { writer_permit_held } => {
                let wait_start = (!writer_permit_held).then(Instant::now);
                let guard = self.inner.writer.lock();
                if let Some(start) = wait_start {
                    crate::metrics::record_sqlite_writer_wait(start.elapsed());
                }
                ReadConnGuard::Writer(guard)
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
}

#[cfg(test)]
pub(super) mod test_helpers {
    use super::*;

    pub(super) fn sample_drive(id: &str, name: &str) -> DriveRecord {
        DriveRecord {
            drive_id: id.to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok1".to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        }
    }

    pub(super) fn sample_node(
        id: &str,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        is_dir: bool,
    ) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: drive_id.to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".to_string()
            } else {
                "video/x-matroska".to_string()
            },
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    pub(super) fn assert_fts5_integrity(db: &BlockingReadDb) {
        let conn = db.inner.writer.lock();
        conn.execute(
            "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('integrity-check')",
            [],
        )
        .expect("FTS5 integrity-check must succeed");
    }

    pub(super) fn assert_fts5_triggers_present(db: &BlockingReadDb) {
        let conn = db.inner.writer.lock();
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'trigger'
                   AND name IN ('gd_nodes_fts_ai', 'gd_nodes_fts_ad', 'gd_nodes_fts_au')
                 ORDER BY name ASC",
            )
            .unwrap();
        let names: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            names,
            vec!["gd_nodes_fts_ad", "gd_nodes_fts_ai", "gd_nodes_fts_au"],
            "all three FTS5 triggers must exist in sqlite_master"
        );
    }

    pub(super) fn make_bulk_nodes(drive_id: &str, prefix: &str, count: usize) -> Vec<CloudNode> {
        let dir_id = format!("{}_dir", drive_id);
        let mut nodes = Vec::with_capacity(count);
        nodes.push(sample_node(&dir_id, drive_id, drive_id, "BulkSeason", true));
        for i in 1..count {
            nodes.push(sample_node(
                &format!("{}_f_{}", drive_id, i),
                drive_id,
                &dir_id,
                &format!("{}Episode_{:04}.mkv", prefix, i),
                false,
            ));
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::*;
    use super::*;
    use rusqlite::TransactionBehavior;
    use std::time::Duration;
    use tempfile::TempDir;

    #[test]
    fn test_reader_pool_reads_concurrently_during_open_write_transaction() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("wal_concurrent.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv1", "MediaDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("dir1", "drv1", "drv1", "Movies", true),
                sample_node("file1", "drv1", "dir1", "film.mkv", false),
            ],
        )
        .unwrap();

        // Hold both the writer mutex and an active SQLite IMMEDIATE write transaction.
        let mut writer = db.inner.writer.lock();
        let tx = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        tx.execute(
            "INSERT INTO gd_nodes (
                id, drive_id, parent_id, name, mime_type, is_dir, size,
                md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            ) VALUES ('file2', 'drv1', 'dir1', 'uncommitted.mkv', 'video/x-matroska', 0, 2048, '', 1000, '', '', 0)",
            [],
        )
        .unwrap();

        // Concurrent reader queries on another thread must succeed immediately without waiting on writer.
        let db_reader = db.clone();
        let handle = std::thread::spawn(move || {
            let drives = db_reader.list_drives().unwrap();
            let children = db_reader.browse_children("drv1", "dir1").unwrap();
            let all_nodes = db_reader.list_all_drive_nodes("drv1").unwrap();
            let cfg = db_reader.load_config().unwrap();
            (
                drives.len(),
                children.len(),
                all_nodes.len(),
                cfg.server.gd_webhook_path,
            )
        });

        let (drive_cnt, child_cnt, all_cnt, webhook_path) = handle.join().unwrap();
        assert_eq!(drive_cnt, 1);
        // WAL snapshot isolation: reader sees committed rows only (not uncommitted file2)
        assert_eq!(child_cnt, 1);
        assert_eq!(all_cnt, 3); // root + dir1 + file1
        assert!(!webhook_path.is_empty());

        tx.commit().unwrap();
        drop(writer);

        // Once committed, readers immediately see the new row.
        let children_after = db.browse_children("drv1", "dir1").unwrap();
        assert_eq!(children_after.len(), 2);
    }

    #[test]
    fn test_reader_connections_enforce_query_only() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("readonly_check.db"))
            .unwrap()
            .blocking();
        let rconn = db.read_conn();
        let res = rconn.execute(
            "INSERT INTO app_kv (key, val) VALUES ('should_fail', '1')",
            [],
        );
        assert!(
            res.is_err(),
            "read-only WAL reader connection must reject writes"
        );
    }

    #[tokio::test]
    async fn test_run_blocking_offloads_and_propagates_results() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("blocking.db")).unwrap();
        let drive = sample_drive("drv_b", "BlockingDrive");
        db.upsert_drive(&drive).await.unwrap();

        let count = db
            .run_blocking(|db| Ok(db.list_drives()?.len()))
            .await
            .unwrap();
        assert_eq!(count, 1);

        let err: Result<()> = db.run_blocking(|_db| Err(anyhow::anyhow!("boom"))).await;
        assert!(err.is_err());
    }

    #[test]
    fn test_sanitize_drive_segment_neutralizes_separators_traversal_and_controls() {
        // Rclone `/` compatibility preserved
        assert_eq!(
            Database::sanitize_drive_segment("A/B.mkv"),
            "A\u{FF0F}B.mkv"
        );
        // Backslash neutralized
        assert_eq!(
            Database::sanitize_drive_segment(r"..\canary.mkv"),
            "..\u{FF3C}canary.mkv"
        );
        assert_eq!(
            Database::sanitize_drive_segment("../canary.mkv"),
            "..\u{FF0F}canary.mkv"
        );
        // Reserved traversal segments neutralized
        assert_eq!(Database::sanitize_drive_segment(".."), "\u{FF0E}\u{FF0E}");
        assert_eq!(Database::sanitize_drive_segment("."), "\u{FF0E}");
        // NUL and control characters stripped
        assert_eq!(
            Database::sanitize_drive_segment("ep\0\n\r\t01.mkv"),
            "ep01.mkv"
        );
        assert_eq!(Database::sanitize_drive_segment("\0\n"), "_");
        assert_eq!(Database::sanitize_drive_segment(""), "_");
    }

    #[test]
    fn test_health_check_and_checkpoint_wal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("wal_test.db");
        let db_handle = Database::open(&db_path).unwrap();
        let db = db_handle.blocking();

        // Healthy DB passes health_check.
        db.health_check()
            .expect("healthy DB must pass health_check");

        // Write data so WAL contains frames, then checkpoint with TRUNCATE.
        let mut cfg = db_handle.load_config().unwrap();
        cfg.server.debounce_seconds = 12;
        db.save_config(&cfg).unwrap();

        let (busy, _log_frames, _checkpointed) = db
            .checkpoint_wal()
            .expect("PRAGMA wal_checkpoint(TRUNCATE) should succeed");
        assert_eq!(busy, 0, "checkpoint should not be busy when idle");

        let wal_path = db_path.with_extension("db-wal");
        if wal_path.exists() {
            assert_eq!(
                std::fs::metadata(&wal_path).unwrap().len(),
                0,
                "WAL file should be truncated to 0 bytes after TRUNCATE checkpoint"
            );
        }

        // Dropping app_kv simulates schema/storage failure and causes health_check to fail.
        {
            let writer = db_handle.lock_writer_raw();
            writer.execute("DROP TABLE app_kv", []).unwrap();
        }
        assert!(
            db.health_check().is_err(),
            "health_check must return Err when SQLite query fails"
        );
    }

    #[test]
    fn test_reader_pool_saturation_with_concurrent_writer() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("reader_saturation.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_sat", "SatDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("dir_sat", "drv_sat", "drv_sat", "Movies", true),
                sample_node("file_sat", "drv_sat", "dir_sat", "Item.mkv", false),
            ],
        )
        .unwrap();

        let reader_count = READER_POOL_SIZE * 3; // 18 > READER_POOL_SIZE (6)
        let barrier = Arc::new(std::sync::Barrier::new(reader_count + 1));

        let mut handles = Vec::with_capacity(reader_count + 1);
        for r_idx in 0..reader_count {
            let db_r = db.clone();
            let bar = barrier.clone();
            handles.push(std::thread::spawn(move || {
                bar.wait();
                for _ in 0..20 {
                    let drv = db_r.get_drive("drv_sat").unwrap().unwrap();
                    assert_eq!(drv.drive_id, "drv_sat");
                    let children = db_r.browse_children("drv_sat", "dir_sat").unwrap();
                    assert!(!children.is_empty());
                    let _ = db_r.load_config().unwrap();
                    if r_idx % 2 == 0 {
                        let _ = db_r.list_drives().unwrap();
                    }
                }
            }));
        }

        // Concurrent active writer updating drive metadata and kv entries.
        let db_w = db.clone();
        let bar_w = barrier.clone();
        handles.push(std::thread::spawn(move || {
            bar_w.wait();
            for i in 0..20 {
                let mut d = sample_drive("drv_sat", "SatDrive");
                d.start_page_token = format!("tok_{}", i);
                db_w.upsert_drive(&d).unwrap();
                db_w.set_kv("reader_sat_marker", &format!("v{}", i))
                    .unwrap();
            }
        }));

        for h in handles {
            h.join()
                .expect("reader/writer thread must complete cleanly without deadlock");
        }
        assert_eq!(
            db.get_kv("reader_sat_marker").unwrap().as_deref(),
            Some("v19")
        );
    }

    #[test]
    fn test_reader_saturation_does_not_stall_two_worker_runtime() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _ = crate::metrics::install_prometheus_recorder();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let tmp = TempDir::new().unwrap();
            let db = Database::open(&tmp.path().join("reader_sat_async.db")).unwrap();
            db.upsert_drive(&sample_drive("drv_async_sat", "AsyncSatDrive"))
                .await
                .unwrap();

            let entered = Arc::new(AtomicUsize::new(0));
            let mut release_txs = Vec::with_capacity(READER_POOL_SIZE);
            let mut held_handles = Vec::with_capacity(READER_POOL_SIZE);

            for _ in 0..READER_POOL_SIZE {
                let db_c = db.clone();
                let entered_c = Arc::clone(&entered);
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                release_txs.push(tx);
                held_handles.push(tokio::spawn(async move {
                    db_c.run_blocking(move |bdb| {
                        entered_c.fetch_add(1, Ordering::SeqCst);
                        let drives = bdb.list_drives()?;
                        assert_eq!(drives.len(), 1);
                        rx.recv().expect("release signal");
                        Ok(())
                    })
                    .await
                }));
            }

            // Wait for all 6 reader permits to be checked out inside spawn_blocking.
            let deadline = Instant::now() + Duration::from_secs(5);
            while entered.load(Ordering::SeqCst) < READER_POOL_SIZE {
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for all {} reader permits to be acquired",
                    READER_POOL_SIZE
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert_eq!(db.reader_available_permits(), 0);

            // Queue additional async readers while all 6 reader permits are saturated.
            let mut queued_handles = Vec::new();
            for _ in 0..4 {
                let db_c = db.clone();
                queued_handles.push(tokio::spawn(async move { db_c.list_drives().await }));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(db.reader_available_permits(), 0);

            // An unrelated async timer and spawned task on this 2-worker runtime must complete
            // promptly without stalling behind saturated SQLite readers.
            let t0 = Instant::now();
            tokio::time::sleep(Duration::from_millis(30)).await;
            let unrelated_val = tokio::spawn(async { 40usize + 2usize }).await.unwrap();
            let elapsed = t0.elapsed();
            assert_eq!(unrelated_val, 42);
            assert!(
                elapsed < Duration::from_millis(500),
                "unrelated async timer stalled on 2-worker runtime while readers were saturated: {:?}",
                elapsed
            );

            // Release all held readers and verify every held and queued reader completes cleanly.
            for tx in release_txs {
                tx.send(()).unwrap();
            }
            for h in held_handles {
                h.await.unwrap().unwrap();
            }
            for h in queued_handles {
                let drives = h.await.unwrap().unwrap();
                assert_eq!(drives.len(), 1);
            }
            assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
        });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_run_blocking_write_reads_on_writer_conn_without_touching_reader_pool() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _ = crate::metrics::install_prometheus_recorder();
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("write_reads_own_conn.db")).unwrap();
        db.upsert_drive(&sample_drive("drv_initial", "InitialDrive"))
            .await
            .unwrap();

        let entered = Arc::new(AtomicUsize::new(0));
        let mut release_txs = Vec::with_capacity(READER_POOL_SIZE);
        let mut held_handles = Vec::with_capacity(READER_POOL_SIZE);

        // Hold all READER_POOL_SIZE reader permits AND all underlying ReaderPool connections.
        for _ in 0..READER_POOL_SIZE {
            let db_c = db.clone();
            let entered_c = Arc::clone(&entered);
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(tx);
            held_handles.push(tokio::spawn(async move {
                db_c.run_blocking(move |bdb| {
                    let _rconn = bdb.read_conn();
                    entered_c.fetch_add(1, Ordering::SeqCst);
                    rx.recv().expect("release signal");
                    Ok(())
                })
                .await
            }));
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        while entered.load(Ordering::SeqCst) < READER_POOL_SIZE {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for all {} reader connections to be checked out",
                READER_POOL_SIZE
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(db.reader_available_permits(), 0);

        // While all ReaderPool connections are held, a run_blocking_write closure performing
        // mixed reads and writes must complete immediately on the owned writer connection
        // instead of parking on ReaderPool's condvar or inflating active readers.
        let write_result = tokio::time::timeout(
            Duration::from_secs(2),
            db.run_blocking_write(|wdb| {
                let before = wdb.list_drives()?;
                assert_eq!(before.len(), 1);
                wdb.upsert_drive(&sample_drive("drv_added", "AddedDrive"))?;
                let after = wdb.get_drive("drv_added")?;
                assert!(after.is_some());
                Ok(wdb.list_drives()?.len())
            }),
        )
        .await
        .expect("run_blocking_write must not park on ReaderPool when all readers are held")
        .unwrap();
        assert_eq!(write_result, 2);

        for tx in release_txs {
            tx.send(()).unwrap();
        }
        for h in held_handles {
            h.await.unwrap().unwrap();
        }
        assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_writer_contention_suspends_on_semaphore_without_extra_blocking_threads() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("writer_contend.db")).unwrap();

        let entered = Arc::new(AtomicBool::new(false));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let db_w0 = db.clone();
        let entered_w0 = Arc::clone(&entered);
        let in_flight_w0 = Arc::clone(&in_flight);
        let max_w0 = Arc::clone(&max_in_flight);
        let writer0 = tokio::spawn(async move {
            db_w0
                .run_blocking_write(move |bdb| {
                    let cur = in_flight_w0.fetch_add(1, Ordering::SeqCst) + 1;
                    max_w0.fetch_max(cur, Ordering::SeqCst);
                    entered_w0.store(true, Ordering::SeqCst);
                    bdb.set_kv("writer_test_0", "held")?;
                    release_rx.recv().expect("release writer0");
                    in_flight_w0.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
                .await
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while !entered.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for writer0 to enter"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(db.writer_available_permits(), 0);
        assert_eq!(in_flight.load(Ordering::SeqCst), 1);

        // Spawn 4 contending async writers; all must suspend on writer_sem without entering
        // spawn_blocking until writer0 finishes.
        let mut pending = Vec::new();
        for i in 1..=4usize {
            let db_c = db.clone();
            let in_flight_c = Arc::clone(&in_flight);
            let max_c = Arc::clone(&max_in_flight);
            pending.push(tokio::spawn(async move {
                db_c.run_blocking_write(move |bdb| {
                    let cur = in_flight_c.fetch_add(1, Ordering::SeqCst) + 1;
                    max_c.fetch_max(cur, Ordering::SeqCst);
                    bdb.set_kv(&format!("writer_test_{}", i), "ok")?;
                    in_flight_c.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
                .await
            }));
        }

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(db.writer_available_permits(), 0);
        assert_eq!(
            in_flight.load(Ordering::SeqCst),
            1,
            "pending writers must suspend on writer_sem without occupying extra spawn_blocking threads"
        );
        for h in &pending {
            assert!(
                !h.is_finished(),
                "pending writer should still be awaiting semaphore"
            );
        }

        // Release writer0 and verify all writers finish sequentially and persist their data.
        release_tx.send(()).unwrap();
        writer0.await.unwrap().unwrap();
        for h in pending {
            h.await.unwrap().unwrap();
        }

        assert_eq!(
            max_in_flight.load(Ordering::SeqCst),
            1,
            "at most one writer closure may occupy a spawn_blocking thread at a time"
        );
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);
        assert_eq!(db.writer_available_permits(), 1);
        assert_eq!(
            db.get_kv("writer_test_0").await.unwrap().as_deref(),
            Some("held")
        );
        for i in 1..=4usize {
            assert_eq!(
                db.get_kv(&format!("writer_test_{}", i))
                    .await
                    .unwrap()
                    .as_deref(),
                Some("ok")
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_sqlite_prometheus_metrics_under_concurrent_load() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        fn parse_prom_value(rendered: &str, metric: &str) -> Option<f64> {
            for line in rendered.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some(rest) = line.strip_prefix(metric) {
                    if rest.starts_with(' ') || rest.starts_with('\t') {
                        return rest.trim().parse::<f64>().ok();
                    }
                }
            }
            None
        }

        let handle = crate::metrics::install_prometheus_recorder().unwrap();
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("prom_metrics.db")).unwrap();
        db.upsert_drive(&sample_drive("drv_prom", "PromDrive"))
            .await
            .unwrap();

        let before = handle.render();
        let reader_count_before =
            parse_prom_value(&before, "strmflow_sqlite_reader_wait_seconds_count").unwrap_or(0.0);
        let writer_count_before =
            parse_prom_value(&before, "strmflow_sqlite_writer_wait_seconds_count").unwrap_or(0.0);

        // Hold 3 concurrent readers and verify active_readers gauge reflects them.
        let held_count = 3usize;
        let entered = Arc::new(AtomicUsize::new(0));
        let mut release_txs = Vec::with_capacity(held_count);
        let mut held_readers = Vec::with_capacity(held_count);
        for _ in 0..held_count {
            let db_c = db.clone();
            let entered_c = Arc::clone(&entered);
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(tx);
            held_readers.push(tokio::spawn(async move {
                db_c.run_blocking(move |bdb| {
                    entered_c.fetch_add(1, Ordering::SeqCst);
                    let _ = bdb.list_drives()?;
                    rx.recv().expect("release metric reader");
                    Ok(())
                })
                .await
            }));
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        while entered.load(Ordering::SeqCst) < held_count {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for metric readers"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let mid = handle.render();
        let active_during = parse_prom_value(&mid, "strmflow_sqlite_active_readers").unwrap_or(0.0);
        assert!(
            active_during >= held_count as f64,
            "expected strmflow_sqlite_active_readers >= {}, got {}; scrape:\n{}",
            held_count,
            active_during,
            mid
        );

        for tx in release_txs {
            tx.send(()).unwrap();
        }
        for h in held_readers {
            h.await.unwrap().unwrap();
        }

        // Run concurrent readers and writers to exercise wait histograms and WAL growth.
        let mut load_handles = Vec::new();
        for _ in 0..8 {
            let db_c = db.clone();
            load_handles.push(tokio::spawn(async move {
                let _ = db_c.list_drives().await?;
                Ok::<(), anyhow::Error>(())
            }));
        }
        for i in 0..4 {
            let db_c = db.clone();
            load_handles.push(tokio::spawn(async move {
                db_c.set_kv(&format!("prom_k_{}", i), "value_payload_for_wal")
                    .await
            }));
        }
        for h in load_handles {
            h.await.unwrap().unwrap();
        }

        let wal_bytes = db.wal_size_bytes();
        crate::metrics::refresh_scrape_gauges(Instant::now(), wal_bytes);

        let after = handle.render();
        let reader_count_after =
            parse_prom_value(&after, "strmflow_sqlite_reader_wait_seconds_count")
                .expect("strmflow_sqlite_reader_wait_seconds_count must be present");
        let writer_count_after =
            parse_prom_value(&after, "strmflow_sqlite_writer_wait_seconds_count")
                .expect("strmflow_sqlite_writer_wait_seconds_count must be present");
        let active_after = parse_prom_value(&after, "strmflow_sqlite_active_readers")
            .expect("strmflow_sqlite_active_readers must be present");
        let wal_metric = parse_prom_value(&after, "strmflow_sqlite_wal_size_bytes")
            .expect("strmflow_sqlite_wal_size_bytes must be present");

        assert!(
            reader_count_after >= reader_count_before + (held_count + 8) as f64,
            "reader wait histogram count should advance by at least {}, before={}, after={}",
            held_count + 8,
            reader_count_before,
            reader_count_after
        );
        assert!(
            writer_count_after >= writer_count_before + 4.0,
            "writer wait histogram count should advance by at least 4, before={}, after={}",
            writer_count_before,
            writer_count_after
        );
        assert!(active_after >= 0.0);
        assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
        assert_eq!(db.writer_available_permits(), 1);
        assert!(wal_bytes > 0, "WAL file should be non-empty after writes");
        assert!(wal_metric >= 0.0);
    }
}
