use crate::models::*;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::{Condvar, Mutex, RwLock};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const READER_POOL_SIZE: usize = 6;
const SQLITE_IN_CHUNK_SIZE: usize = 500;

fn utc_day_bounds(now: DateTime<Utc>) -> (String, String) {
    let date = now.date_naive();
    let start_naive = date.and_hms_opt(0, 0, 0).expect("valid UTC midnight");
    let end_naive = (date + chrono::Days::new(1))
        .and_hms_opt(0, 0, 0)
        .expect("valid next UTC midnight");
    let start = DateTime::<Utc>::from_naive_utc_and_offset(start_naive, Utc);
    let end = DateTime::<Utc>::from_naive_utc_and_offset(end_naive, Utc);
    (start.to_rfc3339(), end.to_rfc3339())
}

const DRIVE_SELECT_COLS: &str = "drive_id, account_id, drive_name, is_team_drive, start_page_token,
                    watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
                    last_full_sync_at, last_inc_sync_at, remark, pool_id,
                    pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
                    pull_stream_cap";

const GD_NODES_FTS5_TRIGGERS_SQL: &str = "
            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_ai AFTER INSERT ON gd_nodes BEGIN
                INSERT INTO gd_nodes_fts(rowid, name) VALUES (new.rowid, new.name);
            END;

            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_ad AFTER DELETE ON gd_nodes BEGIN
                INSERT INTO gd_nodes_fts(gd_nodes_fts, rowid, name) VALUES('delete', old.rowid, old.name);
            END;

            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_au AFTER UPDATE OF name ON gd_nodes
            WHEN old.name != new.name BEGIN
                INSERT INTO gd_nodes_fts(gd_nodes_fts, rowid, name) VALUES('delete', old.rowid, old.name);
                INSERT INTO gd_nodes_fts(rowid, name) VALUES (new.rowid, new.name);
            END;";

const DROP_GD_NODES_FTS5_TRIGGERS_SQL: &str = "
            DROP TRIGGER IF EXISTS gd_nodes_fts_ai;
            DROP TRIGGER IF EXISTS gd_nodes_fts_ad;
            DROP TRIGGER IF EXISTS gd_nodes_fts_au;";

const FTS5_BULK_REBUILD_MIN_ROWS: usize = 256;

fn should_use_bulk_fts5_rebuild_for_replace(
    existing_drive_nodes: usize,
    incoming_nodes: usize,
    total_nodes: usize,
) -> bool {
    let changed_rows = existing_drive_nodes.saturating_add(incoming_nodes);
    if changed_rows < FTS5_BULK_REBUILD_MIN_ROWS {
        return false;
    }
    let remaining_nodes = total_nodes.saturating_sub(existing_drive_nodes);
    let total_nodes_after = remaining_nodes
        .saturating_add(incoming_nodes)
        .saturating_add(1);
    total_nodes_after <= changed_rows.saturating_mul(3)
}

fn should_use_bulk_fts5_rebuild_for_delete(
    existing_drive_nodes: usize,
    total_nodes: usize,
) -> bool {
    if existing_drive_nodes < FTS5_BULK_REBUILD_MIN_ROWS {
        return false;
    }
    let remaining_nodes = total_nodes.saturating_sub(existing_drive_nodes);
    remaining_nodes.saturating_mul(2) <= existing_drive_nodes
}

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

    fn load_or_init_config_on_conn(conn: &Connection) -> Result<AppConfig> {
        let raw: Option<String> = conn
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => serde_json::from_str::<AppConfig>(&s)
                .context("Failed to deserialize persisted AppConfig from app_kv"),
            None => {
                let (auth, generated_password) = AuthConfig::new_initial_from_env();
                let cfg = AppConfig {
                    auth,
                    ..Default::default()
                };
                let s = serde_json::to_string(&cfg)?;
                conn.execute(
                    "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                    params![s],
                )?;
                if let Some(initial_password) = generated_password {
                    tracing::warn!(
                        "Initialized first-run StrmFlow admin credentials (username: {}, password: {}). Save this password and change it after signing in.",
                        cfg.auth.username,
                        initial_password
                    );
                }
                Ok(cfg)
            }
        }
    }

    fn migrate_on_conn(conn: &Connection) -> Result<bool> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_kv (
                key TEXT PRIMARY KEY,
                val TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_accounts (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_account_pools (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                watch_account_id TEXT NOT NULL DEFAULT '',
                drive_name TEXT NOT NULL,
                is_team_drive INTEGER NOT NULL DEFAULT 1,
                start_page_token TEXT NOT NULL DEFAULT '',
                watch_channel_id TEXT NOT NULL DEFAULT '',
                watch_resource_id TEXT NOT NULL DEFAULT '',
                watch_expiration INTEGER,
                total_nodes INTEGER NOT NULL DEFAULT 0,
                last_full_sync_at TEXT,
                last_inc_sync_at TEXT,
                remark TEXT NOT NULL DEFAULT '',
                pool_id TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_drives_watch_channel
                ON gd_drives(watch_channel_id);

            CREATE TABLE IF NOT EXISTS gd_nodes (
                id TEXT PRIMARY KEY,
                drive_id TEXT NOT NULL,
                parent_id TEXT NOT NULL,
                name TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                is_dir INTEGER NOT NULL,
                size INTEGER NOT NULL DEFAULT 0,
                md5_checksum TEXT NOT NULL DEFAULT '',
                modified_time INTEGER NOT NULL DEFAULT 0,
                shortcut_target_id TEXT NOT NULL DEFAULT '',
                shortcut_target_mime TEXT NOT NULL DEFAULT '',
                trashed INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_parent_name
                ON gd_nodes(drive_id, parent_id, name);
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_active_parent_name_dir
                ON gd_nodes(drive_id, parent_id, name, is_dir, id)
                WHERE trashed = 0;
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_active_zero_files
                ON gd_nodes(drive_id, trashed, is_dir, size, shortcut_target_id, id, mime_type)
                WHERE trashed = 0 AND is_dir = 0 AND size = 0 AND shortcut_target_id = '';
            CREATE INDEX IF NOT EXISTS idx_nodes_parent
                ON gd_nodes(parent_id);
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_trashed_dir_name
                ON gd_nodes(drive_id, trashed, is_dir DESC, name ASC);
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_parent_dir_name
                ON gd_nodes(drive_id, parent_id, is_dir DESC, name ASC)
                WHERE trashed = 0;

            CREATE TABLE IF NOT EXISTS sync_tasks (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS self_uploads (
                file_id TEXT PRIMARY KEY,
                md5_checksum TEXT NOT NULL,
                uploaded_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS pending_approvals (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sync_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_sync_history_created
                ON sync_history(created_at);

            CREATE TABLE IF NOT EXISTS media_activity (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                task_name TEXT NOT NULL,
                action TEXT NOT NULL,
                media_title TEXT NOT NULL,
                episode_label TEXT NOT NULL DEFAULT '',
                file_name TEXT NOT NULL DEFAULT '',
                rel_path TEXT NOT NULL DEFAULT '',
                file_size INTEGER NOT NULL DEFAULT 0,
                meta_gc_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_media_activity_action_id
                ON media_activity(action, id DESC);

            CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS workflow_runs (
                id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL,
                created_at TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_workflow_runs_wf_created
                ON workflow_runs(workflow_id, created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_media_activity_created
                ON media_activity(created_at);

            CREATE TABLE IF NOT EXISTS gd_account_drive_roles (
                account_id TEXT NOT NULL,
                drive_id TEXT NOT NULL,
                role TEXT NOT NULL,
                can_read INTEGER NOT NULL DEFAULT 0,
                can_upload INTEGER NOT NULL DEFAULT 0,
                can_trash_move INTEGER NOT NULL DEFAULT 0,
                error TEXT NOT NULL DEFAULT '',
                checked_at TEXT NOT NULL,
                PRIMARY KEY (account_id, drive_id)
            );
            CREATE INDEX IF NOT EXISTS idx_account_drive_roles_drive
                ON gd_account_drive_roles(drive_id);",
        )?;
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN remark TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pool_id TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_concurrency_mode TEXT NOT NULL DEFAULT 'auto'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_concurrency INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_calibrated_at TEXT",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN watch_account_id TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_stream_cap INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // One-time lightweight backfill from existing sync_history if media_activity is empty
        let ma_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap_or(0);
        if ma_cnt == 0 {
            let mut stmt = conn
                .prepare("SELECT created_at, json FROM sync_history ORDER BY id ASC LIMIT 200")?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            for (ts, js) in rows {
                if let Ok(st) = serde_json::from_str::<SyncExecutionStats>(&js) {
                    if st.dry_run {
                        continue;
                    }
                    for act in &st.sample_actions {
                        let (kind, raw_path) = if let Some(rest) = act.strip_prefix("[+STRM] ") {
                            ("added", rest)
                        } else if let Some(rest) = act.strip_prefix("[-STRM] ") {
                            ("deleted", rest)
                        } else if let Some(rest) = act.strip_prefix("[-目录] ") {
                            ("folder_deleted", rest.split(" (-").next().unwrap_or(rest))
                        } else if let Some(rest) = act.strip_prefix("[整目录删除] ") {
                            ("folder_deleted", rest)
                        } else if let Some(rest) = act.strip_prefix("[同名保护] ") {
                            ("spared", rest)
                        } else {
                            continue;
                        };
                        let (title, ep, fname) = parse_media_title_and_episode(raw_path);
                        let _ = conn.execute(
                            "INSERT INTO media_activity (created_at, task_id, task_name, action, media_title, episode_label, file_name, rel_path, file_size, meta_gc_count)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
                            params![
                                ts,
                                st.task_id,
                                st.task_name,
                                kind,
                                title,
                                ep,
                                fname,
                                raw_path,
                                if kind == "deleted" { st.meta_deleted_or_gc as i64 } else { 0 }
                            ],
                        );
                    }
                }
            }
        }
        let fts5_trigram_enabled = Self::init_gd_nodes_fts5(conn);
        Ok(fts5_trigram_enabled)
    }

    fn init_gd_nodes_fts5(conn: &Connection) -> bool {
        let fts_existed: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'gd_nodes_fts')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;

        let setup_res = conn
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS gd_nodes_fts USING fts5(
                    name,
                    content='gd_nodes',
                    content_rowid='rowid',
                    tokenize='trigram'
                );",
            )
            .and_then(|_| conn.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL));

        if let Err(err) = setup_res {
            tracing::warn!(
                "SQLite FTS5 trigram index unavailable; falling back to covering-index LIKE search: {}",
                err
            );
            return false;
        }

        // Backfill once if gd_nodes already has rows and the FTS5 index is empty.
        let has_nodes: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM gd_nodes LIMIT 1)", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            != 0;
        let fts_has_docs: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts_docsize LIMIT 1)",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;

        if has_nodes && (!fts_existed || !fts_has_docs) {
            if let Err(err) = conn.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            ) {
                tracing::warn!(
                    "Failed to backfill gd_nodes_fts trigram index; falling back to LIKE search: {}",
                    err
                );
                return false;
            }
        }
        true
    }

    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.blocking().corrupt_kv_for_test(key, val)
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

impl BlockingReadDb {
    #[allow(dead_code)]
    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }

    #[allow(dead_code)]
    pub fn data_dir(&self) -> Option<&Path> {
        self.inner.data_dir.as_deref()
    }

    #[allow(dead_code)]
    pub fn reload_config(&self) -> Result<AppConfig> {
        let conn = self.read_conn();
        let raw: Option<String> = match conn
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()
        {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Failed to load config from database: {}", e);
                *self.inner.config_cache.write() = Err(msg.clone());
                return Err(anyhow::anyhow!(msg));
            }
        };
        let Some(s) = raw else {
            let msg = "Persisted config entry missing from app_kv".to_string();
            *self.inner.config_cache.write() = Err(msg.clone());
            return Err(anyhow::anyhow!(msg));
        };
        match serde_json::from_str::<AppConfig>(&s) {
            Ok(cfg) => {
                *self.inner.config_cache.write() = Ok(cfg.clone());
                Ok(cfg)
            }
            Err(e) => {
                let msg = format!("Failed to deserialize persisted AppConfig: {}", e);
                *self.inner.config_cache.write() = Err(msg.clone());
                Err(anyhow::anyhow!(msg))
            }
        }
    }
}

impl BlockingWriteDb {
    pub fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let s = serde_json::to_string(cfg)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
            params![s],
        )?;
        *self.inner.config_cache.write() = Ok(cfg.clone());
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let conn = self.read_conn();
        conn.query_row("SELECT val FROM app_kv WHERE key = ?1", params![key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(Into::into)
    }
}

impl BlockingWriteDb {
    pub fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let parsed_config = if key == "config" {
            Some(
                serde_json::from_str::<AppConfig>(val)
                    .context("Failed to deserialize AppConfig for key 'config'")?,
            )
        } else {
            None
        };
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
            params![key, val],
        )?;
        if let Some(cfg) = parsed_config {
            *self.inner.config_cache.write() = Ok(cfg);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        {
            let conn = self.inner.writer.lock();
            conn.execute(
                "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
                params![key, val],
            )?;
        }
        if key == "config" {
            let _ = self.reload_config();
        }
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_accounts(&self) -> Result<Vec<GoogleAccount>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT json FROM gd_accounts ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(acc) = serde_json::from_str::<GoogleAccount>(&r?) {
                out.push(acc);
            }
        }
        Ok(out)
    }

    pub fn get_account(&self, id: &str) -> Result<Option<GoogleAccount>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_account_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM gd_accounts WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Batch-loads accounts matching `ids` in O(1) SQLite queries (chunked only above 500 IDs
    /// to respect SQLite's bind-parameter limit).
    pub fn get_accounts_by_ids(&self, ids: &[String]) -> Result<HashMap<String, GoogleAccount>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_ids: Vec<&str> = Vec::with_capacity(ids.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(ids.len());
        for id in ids {
            if seen.insert(id.as_str()) {
                unique_ids.push(id.as_str());
            }
        }
        let conn = self.read_conn();
        let mut out = HashMap::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(500) {
            #[cfg(test)]
            self.inner
                .query_stats
                .get_accounts_by_ids_calls
                .fetch_add(1, Ordering::Relaxed);
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, json FROM gd_accounts WHERE id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, raw) = row?;
                if let Ok(acc) = serde_json::from_str::<GoogleAccount>(&raw) {
                    out.insert(id, acc);
                }
            }
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn upsert_account(&self, acc: &GoogleAccount) -> Result<()> {
        let s = serde_json::to_string(acc)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params![acc.id, s],
        )?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM gd_accounts WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE account_id = ?1",
            params![id],
        )?;
        tx.execute(
            "UPDATE gd_drives SET watch_account_id = '' WHERE watch_account_id = ?1",
            params![id],
        )?;
        // Remove deleted account from any pool referencing it
        let rows: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, json FROM gd_account_pools")?;
            let collected = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            collected
        };
        for (pid, raw) in rows {
            if let Ok(mut pool) = serde_json::from_str::<AccountPool>(&raw) {
                let before = pool.account_ids.len();
                pool.account_ids.retain(|a| a != id);
                if pool.account_ids.len() != before {
                    let s = serde_json::to_string(&pool)?;
                    tx.execute(
                        "UPDATE gd_account_pools SET json = ?2 WHERE id = ?1",
                        params![pid, s],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn import_service_accounts_tx(
        &self,
        items: &[ServiceAccountImportItem],
        pool_id: &str,
        new_pool_name: &str,
    ) -> Result<(usize, usize, Vec<String>, Option<String>)> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing_accounts: Vec<GoogleAccount> = {
            let mut stmt = tx.prepare("SELECT json FROM gd_accounts ORDER BY rowid ASC")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for r in rows {
                if let Ok(a) = serde_json::from_str::<GoogleAccount>(&r?) {
                    out.push(a);
                }
            }
            out
        };

        let mut added_ids = Vec::with_capacity(items.len());
        let mut updated_count = 0usize;
        let mut created_count = 0usize;

        {
            let mut upsert_stmt =
                tx.prepare("INSERT OR REPLACE INTO gd_accounts (id, json) VALUES (?1, ?2)")?;
            for item in items {
                let existing = existing_accounts
                    .iter()
                    .find(|a| a.is_service_account() && a.email.eq_ignore_ascii_case(&item.email));

                let acc = GoogleAccount {
                    id: existing
                        .map(|e| e.id.clone())
                        .unwrap_or_else(|| format!("sa-{}", uuid::Uuid::new_v4().simple())),
                    name: existing
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| item.default_label.clone()),
                    email: item.email.clone(),
                    auth_type: GoogleAuthType::ServiceAccount,
                    client_id: item.client_id.clone(),
                    client_secret: String::new(),
                    refresh_token: String::new(),
                    sa_private_key: item.sa_private_key.clone(),
                    sa_project_id: item.sa_project_id.clone(),
                    sa_token_uri: item.sa_token_uri.clone(),
                    oauth_scopes: String::new(),
                    qps_limit: item.qps_limit,
                    enabled: true,
                    read_only_lock: item.read_only_lock,
                    created_at: existing.map(|e| e.created_at).unwrap_or_else(Utc::now),
                };

                let s = serde_json::to_string(&acc)?;
                upsert_stmt.execute(params![acc.id, s])?;

                added_ids.push(acc.id);
                if existing.is_some() {
                    updated_count += 1;
                } else {
                    created_count += 1;
                }
            }
        }

        let mut attached_pool_id: Option<String> = None;
        if !pool_id.is_empty() {
            let raw_pool: Option<String> = tx
                .query_row(
                    "SELECT json FROM gd_account_pools WHERE id = ?1",
                    params![pool_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(mut pool) =
                raw_pool.and_then(|s| serde_json::from_str::<AccountPool>(&s).ok())
            {
                for aid in &added_ids {
                    if !pool.account_ids.contains(aid) {
                        pool.account_ids.push(aid.clone());
                    }
                }
                let s = serde_json::to_string(&pool)?;
                tx.execute(
                    "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
                    params![pool.id, s],
                )?;
                attached_pool_id = Some(pool.id);
            }
        } else if !new_pool_name.is_empty() && !added_ids.is_empty() {
            let pool = AccountPool {
                id: format!("pool-{}", uuid::Uuid::new_v4().simple()),
                name: new_pool_name.to_string(),
                description: format!("由 {} 个 Service Account 自动创建", added_ids.len()),
                account_ids: added_ids.clone(),
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 0,
                cooldown_base_secs: 15,
                created_at: Utc::now(),
            };
            let s = serde_json::to_string(&pool)?;
            tx.execute(
                "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
                params![pool.id, s],
            )?;
            attached_pool_id = Some(pool.id);
        }

        tx.commit()?;
        Ok((created_count, updated_count, added_ids, attached_pool_id))
    }

    pub fn cleanup_remove_from_pool_tx(
        &self,
        pool_id: &str,
        targets: &HashSet<String>,
        prune_dangling: bool,
    ) -> Result<Option<(usize, usize)>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let raw_pool: Option<String> = tx
            .query_row(
                "SELECT json FROM gd_account_pools WHERE id = ?1",
                params![pool_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut pool) = raw_pool.and_then(|s| serde_json::from_str::<AccountPool>(&s).ok())
        else {
            return Ok(None);
        };

        let existing_ids: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM gd_accounts")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = HashSet::new();
            for r in rows {
                out.insert(r?);
            }
            out
        };

        let mut removed = 0usize;
        let mut pruned = 0usize;
        let mut next_ids = Vec::with_capacity(pool.account_ids.len());
        for aid in &pool.account_ids {
            if targets.contains(aid) {
                removed += 1;
            } else if prune_dangling && !existing_ids.contains(aid) {
                pruned += 1;
            } else {
                next_ids.push(aid.clone());
            }
        }
        pool.account_ids = next_ids;
        let s = serde_json::to_string(&pool)?;
        tx.execute(
            "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params![pool.id, s],
        )?;
        tx.commit()?;
        Ok(Some((removed, pruned)))
    }

    pub fn cleanup_delete_accounts_tx(
        &self,
        targets: &HashSet<String>,
        allow_bound: bool,
        prune_dangling: bool,
        target_pool_id: &str,
    ) -> Result<(Vec<String>, usize, Vec<serde_json::Value>)> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut primary_drive_names: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut stmt =
                tx.prepare("SELECT account_id, drive_name FROM gd_drives ORDER BY rowid ASC")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for r in rows {
                let (account_id, drive_name) = r?;
                if !account_id.trim().is_empty() {
                    primary_drive_names
                        .entry(account_id)
                        .or_default()
                        .push(drive_name);
                }
            }
        }

        let existing_accounts: HashMap<String, String> = {
            let mut stmt = tx.prepare("SELECT id, json FROM gd_accounts")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut out = HashMap::new();
            for r in rows {
                let (id, raw) = r?;
                if let Ok(acc) = serde_json::from_str::<GoogleAccount>(&raw) {
                    out.insert(id, acc.name);
                }
            }
            out
        };

        let mut deleted_acc: Vec<String> = Vec::new();
        let mut skipped: Vec<serde_json::Value> = Vec::new();

        {
            let mut del_acc_stmt = tx.prepare("DELETE FROM gd_accounts WHERE id = ?1")?;
            let mut del_roles_stmt =
                tx.prepare("DELETE FROM gd_account_drive_roles WHERE account_id = ?1")?;
            let mut clear_watch_stmt = tx.prepare(
                "UPDATE gd_drives SET watch_account_id = '' WHERE watch_account_id = ?1",
            )?;

            for aid in targets {
                if !allow_bound {
                    if let Some(dnames) = primary_drive_names.get(aid) {
                        let name = existing_accounts
                            .get(aid)
                            .cloned()
                            .unwrap_or_else(|| aid.clone());
                        skipped.push(serde_json::json!({
                            "account_id": aid,
                            "name": name,
                            "drives": dnames,
                        }));
                        continue;
                    }
                }
                if existing_accounts.contains_key(aid) {
                    del_acc_stmt.execute(params![aid])?;
                    del_roles_stmt.execute(params![aid])?;
                    clear_watch_stmt.execute(params![aid])?;
                    deleted_acc.push(aid.clone());
                }
            }
        }

        let mut pruned = 0usize;
        if !deleted_acc.is_empty() || prune_dangling {
            let deleted_set: HashSet<&str> = deleted_acc.iter().map(|s| s.as_str()).collect();
            let remaining_existing_ids: HashSet<&str> = existing_accounts
                .keys()
                .map(|s| s.as_str())
                .filter(|id| !deleted_set.contains(*id))
                .collect();

            let pool_rows: Vec<(String, String)> = {
                let mut stmt =
                    tx.prepare("SELECT id, json FROM gd_account_pools ORDER BY rowid ASC")?;
                let collected = stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .filter_map(|r| r.ok())
                    .collect();
                collected
            };

            let mut update_pool_stmt =
                tx.prepare("UPDATE gd_account_pools SET json = ?2 WHERE id = ?1")?;
            for (pid, raw) in pool_rows {
                if let Ok(mut pool) = serde_json::from_str::<AccountPool>(&raw) {
                    let mut changed = false;
                    if !deleted_set.is_empty() {
                        let before_del = pool.account_ids.len();
                        pool.account_ids
                            .retain(|id| !deleted_set.contains(id.as_str()));
                        if pool.account_ids.len() != before_del {
                            changed = true;
                        }
                    }
                    if prune_dangling && (target_pool_id.is_empty() || pool.id == target_pool_id) {
                        let before_prune = pool.account_ids.len();
                        pool.account_ids
                            .retain(|id| remaining_existing_ids.contains(id.as_str()));
                        let diff = before_prune - pool.account_ids.len();
                        if diff > 0 {
                            pruned += diff;
                            changed = true;
                        }
                    }
                    if changed {
                        let s = serde_json::to_string(&pool)?;
                        update_pool_stmt.execute(params![pid, s])?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok((deleted_acc, pruned, skipped))
    }
}

#[derive(Debug, Clone)]
pub struct ServiceAccountImportItem {
    pub email: String,
    pub default_label: String,
    pub client_id: String,
    pub sa_private_key: String,
    pub sa_project_id: String,
    pub sa_token_uri: String,
    pub qps_limit: Option<f64>,
    pub read_only_lock: bool,
}

impl BlockingReadDb {
    pub fn list_pools(&self) -> Result<Vec<AccountPool>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT json FROM gd_account_pools ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(p) = serde_json::from_str::<AccountPool>(&r?) {
                out.push(p);
            }
        }
        Ok(out)
    }

    pub fn get_pool(&self, id: &str) -> Result<Option<AccountPool>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_pool_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM gd_account_pools WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }
}

impl BlockingWriteDb {
    pub fn upsert_pool(&self, pool: &AccountPool) -> Result<()> {
        let s = serde_json::to_string(pool)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params![pool.id, s],
        )?;
        Ok(())
    }

    pub fn delete_pool(&self, id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM gd_account_pools WHERE id = ?1", params![id])?;
        tx.execute(
            "UPDATE gd_drives SET pool_id = '' WHERE pool_id = ?1",
            params![id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_account_drive_role(&self, r: &AccountDriveRole) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_account_drive_roles (
                account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                r.account_id,
                r.drive_id,
                r.role,
                if r.can_read { 1 } else { 0 },
                if r.can_upload { 1 } else { 0 },
                if r.can_trash_move { 1 } else { 0 },
                r.error,
                r.checked_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_account_drive_roles(&self) -> Result<Vec<AccountDriveRole>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles ORDER BY drive_id ASC, account_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let checked_s: String = r.get(7)?;
            Ok(AccountDriveRole {
                account_id: r.get(0)?,
                drive_id: r.get(1)?,
                role: r.get(2)?,
                can_read: r.get::<_, i64>(3)? != 0,
                can_upload: r.get::<_, i64>(4)? != 0,
                can_trash_move: r.get::<_, i64>(5)? != 0,
                error: r.get(6)?,
                checked_at: DateTime::parse_from_rfc3339(&checked_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_account_drive_roles_for_drive(
        &self,
        drive_id: &str,
    ) -> Result<HashMap<String, AccountDriveRole>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles WHERE drive_id = ?1",
        )?;
        let rows = stmt.query_map(params![drive_id], |r| {
            let checked_s: String = r.get(7)?;
            Ok(AccountDriveRole {
                account_id: r.get(0)?,
                drive_id: r.get(1)?,
                role: r.get(2)?,
                can_read: r.get::<_, i64>(3)? != 0,
                can_upload: r.get::<_, i64>(4)? != 0,
                can_trash_move: r.get::<_, i64>(5)? != 0,
                error: r.get(6)?,
                checked_at: DateTime::parse_from_rfc3339(&checked_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let item = row?;
            out.insert(item.account_id.clone(), item);
        }
        Ok(out)
    }

    fn drive_record_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DriveRecord> {
        let full_s: Option<String> = r.get(9)?;
        let inc_s: Option<String> = r.get(10)?;
        let mode_s: String = r
            .get::<_, Option<String>>(13)?
            .unwrap_or_else(|| "auto".to_string());
        let conc_i: i64 = r.get::<_, Option<i64>>(14)?.unwrap_or(0);
        let cal_s: Option<String> = r.get(15)?;
        let cap_i: i64 = r.get::<_, Option<i64>>(17)?.unwrap_or(0);
        Ok(DriveRecord {
            drive_id: r.get(0)?,
            account_id: r.get(1)?,
            watch_account_id: r.get::<_, Option<String>>(16)?.unwrap_or_default(),
            pool_id: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
            pull_concurrency_mode: if mode_s == "manual" {
                "manual".to_string()
            } else {
                "auto".to_string()
            },
            pull_concurrency: conc_i.max(0) as usize,
            pull_stream_cap: cap_i.max(0) as usize,
            pull_calibrated_at: cal_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
            drive_name: r.get(2)?,
            remark: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            is_team_drive: r.get::<_, i64>(3)? != 0,
            start_page_token: r.get(4)?,
            watch_channel_id: r.get(5)?,
            watch_resource_id: r.get(6)?,
            watch_expiration: r.get(7)?,
            total_nodes: r.get(8)?,
            last_full_sync_at: full_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
            last_inc_sync_at: inc_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
        })
    }

    pub fn list_drives(&self) -> Result<Vec<DriveRecord>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .list_drives_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn();
        let sql = format!(
            "SELECT {} FROM gd_drives ORDER BY drive_name ASC",
            DRIVE_SELECT_COLS
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::drive_record_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_drive(&self, drive_id: &str) -> Result<Option<DriveRecord>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_drive_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn();
        let sql = format!(
            "SELECT {} FROM gd_drives WHERE drive_id = ?1",
            DRIVE_SELECT_COLS
        );
        let row = conn
            .query_row(&sql, params![drive_id], Self::drive_record_from_row)
            .optional()?;
        Ok(row)
    }

    pub fn find_drive_by_channel(&self, channel_id: &str) -> Result<Option<DriveRecord>> {
        if channel_id.is_empty() {
            return Ok(None);
        }
        let conn = self.read_conn();
        let sql = format!(
            "SELECT {} FROM gd_drives WHERE watch_channel_id = ?1 LIMIT 1",
            DRIVE_SELECT_COLS
        );
        let row = conn
            .query_row(&sql, params![channel_id], Self::drive_record_from_row)
            .optional()?;
        Ok(row)
    }
}

impl BlockingWriteDb {
    pub fn upsert_drive(&self, d: &DriveRecord) -> Result<()> {
        let conn = self.lock_writer();
        let mode = if d.pull_concurrency_mode == "manual" {
            "manual"
        } else {
            "auto"
        };
        conn.execute(
            "INSERT OR REPLACE INTO gd_drives (
                drive_id, account_id, drive_name, is_team_drive, start_page_token,
                watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
                last_full_sync_at, last_inc_sync_at, remark, pool_id,
                pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
                pull_stream_cap
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                d.drive_id,
                d.account_id,
                d.drive_name,
                if d.is_team_drive { 1 } else { 0 },
                d.start_page_token,
                d.watch_channel_id,
                d.watch_resource_id,
                d.watch_expiration,
                d.total_nodes,
                d.last_full_sync_at.map(|t| t.to_rfc3339()),
                d.last_inc_sync_at.map(|t| t.to_rfc3339()),
                d.remark,
                d.pool_id,
                mode,
                d.pull_concurrency as i64,
                d.pull_calibrated_at.map(|t| t.to_rfc3339()),
                d.watch_account_id,
                d.pull_stream_cap as i64,
            ],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO gd_nodes (
                id, drive_id, parent_id, name, mime_type, is_dir, size,
                md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            ) VALUES (?1, ?1, '', ?2, 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0)",
            params![d.drive_id, d.drive_name],
        )?;
        Ok(())
    }

    /// Saves the auto-calibrated stream count for a drive ONLY when its mode is `"auto"`.
    /// When `finalized == true`, stamps `pull_calibrated_at` (locked); when `false`, leaves
    /// `pull_calibrated_at` NULL so normal pulls use the baseline while UI offers "Continue probing".
    pub fn save_drive_calibrated_concurrency(
        &self,
        drive_id: &str,
        concurrency: usize,
        finalized: bool,
    ) -> Result<()> {
        let conn = self.lock_writer();
        let cal_ts: Option<String> = if finalized {
            Some(Utc::now().to_rfc3339())
        } else {
            None
        };
        conn.execute(
            "UPDATE gd_drives
             SET pull_concurrency = ?2, pull_calibrated_at = ?3
             WHERE drive_id = ?1 AND pull_concurrency_mode != 'manual'",
            params![drive_id, concurrency.max(1) as i64, cal_ts],
        )?;
        Ok(())
    }

    /// Clears a drive's locked calibration so the next full-tree pull runs ramp-up calibration again.
    pub fn reset_drive_calibration(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_drives
             SET pull_concurrency_mode = 'auto', pull_concurrency = 0, pull_calibrated_at = NULL
             WHERE drive_id = ?1",
            params![drive_id],
        )?;
        Ok(())
    }

    /// Updates only the Google Drive Push watch channel columns for a drive without touching
    /// sync cursors (`start_page_token`), `total_nodes`, sync timestamps, or concurrency fields.
    pub fn update_drive_watch_channel(
        &self,
        drive_id: &str,
        watch_channel_id: &str,
        watch_resource_id: &str,
        watch_expiration: Option<i64>,
    ) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_drives
             SET watch_channel_id = ?2, watch_resource_id = ?3, watch_expiration = ?4
             WHERE drive_id = ?1",
            params![
                drive_id,
                watch_channel_id,
                watch_resource_id,
                watch_expiration
            ],
        )?;
        Ok(())
    }

    pub fn delete_drive(&self, drive_id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
            let existing_drive_nodes: usize = tx
                .query_row(
                    "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                    params![drive_id],
                    |r| r.get::<_, i64>(0),
                )?
                .max(0) as usize;
            let total_nodes: usize = tx
                .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                .max(0) as usize;
            should_use_bulk_fts5_rebuild_for_delete(existing_drive_nodes, total_nodes)
        } else {
            false
        };
        if use_bulk_fts5_rebuild {
            tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        }
        tx.execute(
            "DELETE FROM gd_nodes WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_drives WHERE drive_id = ?1",
            params![drive_id],
        )?;
        if use_bulk_fts5_rebuild {
            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            tx.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
            let existing_drive_nodes: usize = tx
                .query_row(
                    "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                    params![drive.drive_id],
                    |r| r.get::<_, i64>(0),
                )?
                .max(0) as usize;
            let total_nodes: usize = tx
                .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                .max(0) as usize;
            should_use_bulk_fts5_rebuild_for_replace(existing_drive_nodes, nodes.len(), total_nodes)
        } else {
            false
        };
        if use_bulk_fts5_rebuild {
            tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        }
        tx.execute(
            "DELETE FROM gd_nodes WHERE drive_id = ?1",
            params![drive.drive_id],
        )?;
        tx.execute(
            "INSERT INTO gd_nodes (
                id, drive_id, parent_id, name, mime_type, is_dir, size,
                md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            ) VALUES (?1, ?1, '', ?2, 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0)",
            params![drive.drive_id, drive.drive_name],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gd_nodes (
                    id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for n in nodes {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }
        let alive_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive.drive_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_full_sync_at = ?4
             WHERE drive_id = ?1",
            params![
                drive.drive_id,
                drive.start_page_token,
                alive_count,
                Utc::now().to_rfc3339()
            ],
        )?;
        if use_bulk_fts5_rebuild {
            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            tx.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        let conn = self.read_conn();
        Self::get_node_on_conn(&conn, id)
    }

    fn get_node_on_conn(conn: &Connection, id: &str) -> Result<Option<CloudNode>> {
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes WHERE id = ?1",
            params![id],
            |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let conn = self.read_conn();
        Self::resolve_node_path_on_conn(&conn, id)
    }

    fn resolve_node_path_on_conn(conn: &Connection, id: &str) -> Result<Option<String>> {
        let mut parts = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        while !cur.is_empty() {
            if !visited.insert(cur.clone()) {
                return Ok(None);
            }
            let Some(node) = Self::get_node_on_conn(conn, &cur)? else {
                return Ok(None);
            };
            if node.trashed {
                return Ok(None);
            }
            parts.push(Database::sanitize_drive_segment(&node.name));
            if node.parent_id.is_empty() || node.id == node.drive_id {
                parts.reverse();
                return Ok(Some(format!("/{}", parts.join("/"))));
            }
            cur = node.parent_id;
        }
        Ok(None)
    }

    fn resolve_ancestor_path_cached<F>(
        start_id: &str,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<Option<String>>
    where
        F: FnMut(&str) -> Result<Option<(String, String, String, String, bool)>>,
    {
        if start_id.is_empty() {
            return Ok(None);
        }
        if let Some(cached) = cache.get(start_id) {
            return Ok(cached.clone());
        }

        let mut chain: Vec<(String, String)> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut cur = start_id.to_string();

        let base_path: Option<String> = loop {
            if let Some(cached) = cache.get(&cur) {
                break cached.clone();
            }
            if !visited.insert(cur.clone()) {
                break None;
            }
            let Some((id, drive_id, parent_id, name, trashed)) = fetch_node(&cur)? else {
                cache.insert(cur, None);
                break None;
            };
            if trashed {
                cache.insert(id, None);
                break None;
            }
            let seg = Database::sanitize_drive_segment(&name);
            if parent_id.is_empty() || id == drive_id {
                let root_path = format!("/{}", seg);
                cache.insert(id, Some(root_path.clone()));
                break Some(root_path);
            }
            chain.push((id, seg));
            cur = parent_id;
        };

        match base_path {
            Some(mut acc) => {
                for (nid, seg) in chain.into_iter().rev() {
                    acc = format!("{}/{}", acc, seg);
                    cache.insert(nid, Some(acc.clone()));
                }
                Ok(Some(acc))
            }
            None => {
                for (nid, _) in chain {
                    cache.insert(nid, None);
                }
                Ok(None)
            }
        }
    }

    fn resolve_matched_node_path_cached<F>(
        n: &CloudNode,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> Result<Option<(String, String, String, String, bool)>>,
    {
        if n.trashed {
            return Ok(format!("/{}", n.name));
        }
        let seg = Database::sanitize_drive_segment(&n.name);
        let resolved = if n.parent_id.is_empty() || n.id == n.drive_id {
            Some(format!("/{}", seg))
        } else if n.parent_id == n.id {
            None
        } else {
            Self::resolve_ancestor_path_cached(&n.parent_id, cache, fetch_node)?
                .map(|parent_path| format!("{}/{}", parent_path, seg))
        };
        cache.insert(n.id.clone(), resolved.clone());
        Ok(resolved.unwrap_or_else(|| format!("/{}", n.name)))
    }

    fn resolve_nodes_paths_on_conn(conn: &Connection, nodes: &[CloudNode]) -> Result<Vec<String>> {
        let mut cache: HashMap<String, Option<String>> = HashMap::new();
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
        )?;
        type NodeAncestorRow = (String, String, String, String, bool);
        let mut fetch_node = |id: &str| -> Result<Option<NodeAncestorRow>> {
            stmt.query_row(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()
            .map_err(Into::into)
        };

        let mut paths = Vec::with_capacity(nodes.len());
        for n in nodes {
            paths.push(Self::resolve_matched_node_path_cached(
                n,
                &mut cache,
                &mut fetch_node,
            )?);
        }
        Ok(paths)
    }

    /// Batch-loads nodes and resolves their full paths on a single read connection.
    ///
    /// - Chunks `IN (...)` queries to at most `SQLITE_IN_CHUNK_SIZE` (500) IDs.
    /// - Reuses `resolve_ancestor_path_cached` so shared ancestor chains are walked once.
    /// - Matches exact `(get_node(id), resolve_node_path(id))` semantics (including `trashed` nodes
    ///   returning `(node, None)`).
    pub fn get_nodes_with_paths_batch(
        &self,
        file_ids: &[&str],
    ) -> Result<HashMap<String, (CloudNode, Option<String>)>> {
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn();
        let mut nodes_by_id: HashMap<String, CloudNode> = HashMap::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter().copied()), |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            })?;
            for row in rows {
                let node = row?;
                nodes_by_id.insert(node.id.clone(), node);
            }
        }

        if nodes_by_id.is_empty() {
            return Ok(HashMap::new());
        }

        let mut path_cache: HashMap<String, Option<String>> =
            HashMap::with_capacity(nodes_by_id.len());
        let mut anc_stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
        )?;
        type NodeAncestorRow = (String, String, String, String, bool);
        let mut fetch_node = |id: &str| -> Result<Option<NodeAncestorRow>> {
            if let Some(n) = nodes_by_id.get(id) {
                return Ok(Some((
                    n.id.clone(),
                    n.drive_id.clone(),
                    n.parent_id.clone(),
                    n.name.clone(),
                    n.trashed,
                )));
            }
            anc_stmt
                .query_row(params![id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? != 0,
                    ))
                })
                .optional()
                .map_err(Into::into)
        };

        let mut resolved_paths: HashMap<String, Option<String>> =
            HashMap::with_capacity(nodes_by_id.len());
        for (id, n) in &nodes_by_id {
            let path = if n.trashed {
                path_cache.insert(id.clone(), None);
                None
            } else {
                let seg = Database::sanitize_drive_segment(&n.name);
                let resolved = if n.parent_id.is_empty() || n.id == n.drive_id {
                    Some(format!("/{}", seg))
                } else if n.parent_id == n.id {
                    None
                } else {
                    Self::resolve_ancestor_path_cached(
                        &n.parent_id,
                        &mut path_cache,
                        &mut fetch_node,
                    )?
                    .map(|parent_path| format!("{}/{}", parent_path, seg))
                };
                path_cache.insert(id.clone(), resolved.clone());
                resolved
            };
            resolved_paths.insert(id.clone(), path);
        }

        let mut out = HashMap::with_capacity(nodes_by_id.len());
        for (id, node) in nodes_by_id {
            let path = resolved_paths.remove(&id).flatten();
            out.insert(id, (node, path));
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_nodes (
                id, drive_id, parent_id, name, mime_type, is_dir, size,
                md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let conn = self.lock_writer();
        let file_count: i64 = conn.query_row(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION ALL
                SELECT g.id, g.is_dir FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             SELECT COUNT(*) FROM sub WHERE is_dir = 0",
            params![folder_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "WITH RECURSIVE sub(id) AS (
                SELECT id FROM gd_nodes WHERE id = ?1
                UNION ALL
                SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
            params![folder_id],
        )?;
        Ok(file_count as usize)
    }

    pub fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute("DELETE FROM gd_nodes WHERE id = ?1", params![file_id])?;
        Ok(())
    }

    pub fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1",
            params![file_id, new_parent_id],
        )?;
        Ok(())
    }

    pub fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET name = ?2 WHERE id = ?1",
            params![file_id, new_name],
        )?;
        Ok(())
    }

    pub fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
            params![drive_id, alive_count],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn refresh_drive_stats_and_token(&self, drive_id: &str, new_token: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
             WHERE drive_id = ?1",
            params![drive_id, new_token, alive_count, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Atomically applies all staged incremental node mutations (upserts, subtree deletes,
    /// single-node deletes) and optionally advances `start_page_token` inside ONE SQLite
    /// transaction. Eliminates both per-row implicit commit IO amplification and half-applied
    /// state on crash/task failure.
    pub fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;

        if !upserts.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gd_nodes (
                    id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for n in upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        for folder_id in deleted_dir_ids {
            tx.execute(
                "WITH RECURSIVE sub(id) AS (
                    SELECT id FROM gd_nodes WHERE id = ?1
                    UNION ALL
                    SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
                 )
                 DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
                params![folder_id],
            )?;
        }

        if !deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        let alive_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        if let Some(tok) = new_token {
            tx.execute(
                "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
                 WHERE drive_id = ?1",
                params![drive_id, tok, alive_count, Utc::now().to_rfc3339()],
            )?;
        } else {
            tx.execute(
                "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
                params![drive_id, alive_count],
            )?;
        }

        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let conn = self.read_conn();
        let file_count: i64 = conn.query_row(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION ALL
                SELECT g.id, g.is_dir FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             SELECT COUNT(*) FROM sub WHERE is_dir = 0",
            params![folder_id],
            |r| r.get(0),
        )?;
        Ok(file_count as usize)
    }

    pub fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id, name], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(dead_code)]
    pub fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let conn = self.read_conn();
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND id != ?4 AND trashed = 0
             LIMIT 1",
            params![drive_id, parent_id, name, excluded_id],
            |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "WITH RECURSIVE sub(id, drive_id, parent_id, name, mime_type, is_dir, size,
                               md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed) AS (
                SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                       g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                FROM gd_nodes g
                WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                UNION ALL
                SELECT c.id, c.drive_id, c.parent_id, c.name, c.mime_type, c.is_dir, c.size,
                       c.md5_checksum, c.modified_time, c.shortcut_target_id, c.shortcut_target_mime, c.trashed
                FROM gd_nodes c
                JOIN sub s ON c.parent_id = s.id
                WHERE c.trashed = 0
            )
            SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                   md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            FROM sub",
        )?;
        let rows = stmt.query_map(params![drive_id, root_folder_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut by_parent: std::collections::HashMap<String, Vec<CloudNode>> =
            std::collections::HashMap::new();
        for r in rows {
            let node = r?;
            by_parent
                .entry(node.parent_id.clone())
                .or_default()
                .push(node);
        }
        let mut out = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        let mut visited_dirs: HashSet<String> = HashSet::new();
        visited_dirs.insert(root_folder_id.to_string());
        queue.push_back((root_folder_id.to_string(), String::new()));
        while let Some((dir_id, prefix)) = queue.pop_front() {
            if let Some(children) = by_parent.remove(&dir_id) {
                for child in children {
                    let seg = Database::sanitize_drive_segment(&child.name);
                    let rel = if prefix.is_empty() {
                        seg
                    } else {
                        format!("{}/{}", prefix, seg)
                    };
                    if child.is_dir && visited_dirs.insert(child.id.clone()) {
                        queue.push_back((child.id.clone(), rel.clone()));
                    }
                    out.push((child, rel));
                }
            }
        }
        Ok(out)
    }

    pub fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let conn = self.read_conn();
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty() && segments[0] == root_node.name {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let next: Option<String> = conn
                .query_row(
                    "SELECT id FROM gd_nodes
                     WHERE drive_id = ?1 AND parent_id = ?2
                       AND (name = ?3 OR REPLACE(name, '/', '／') = ?3)
                       AND is_dir = 1 AND trashed = 0
                     LIMIT 1",
                    params![drive_id, cur_id, seg],
                    |r| r.get(0),
                )
                .optional()?;
            match next {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }

    pub fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
             WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
             ORDER BY is_dir DESC, name ASC
             LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![drive_id, pid], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    /// Reconciles live API direct children of a single folder into SQLite `gd_nodes`.
    /// Upserts all returned children and removes direct children that no longer exist in this folder.
    pub fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let live_ids: HashSet<&str> = live_children.iter().map(|n| n.id.as_str()).collect();
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;

        let existing_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0",
            )?;
            let rows = stmt.query_map(params![drive_id, pid], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for r in rows {
                ids.push(r?);
            }
            ids
        };

        for old_id in &existing_ids {
            if !live_ids.contains(old_id.as_str()) {
                tx.execute(
                    "DELETE FROM gd_nodes WHERE drive_id = ?1 AND id = ?2 AND parent_id = ?3",
                    params![drive_id, old_id, pid],
                )?;
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO gd_nodes
                 (id, drive_id, parent_id, name, mime_type, is_dir, size, md5_checksum,
                  modified_time, shortcut_target_id, shortcut_target_mime, trashed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                   drive_id=excluded.drive_id,
                   parent_id=excluded.parent_id,
                   name=excluded.name,
                   mime_type=excluded.mime_type,
                   is_dir=excluded.is_dir,
                   size=excluded.size,
                   md5_checksum=excluded.md5_checksum,
                   modified_time=excluded.modified_time,
                   shortcut_target_id=excluded.shortcut_target_id,
                   shortcut_target_mime=excluded.shortcut_target_mime,
                   trashed=excluded.trashed",
            )?;
            for n in live_children {
                stmt.execute(params![
                    n.id,
                    drive_id,
                    pid,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1i64 } else { 0i64 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1i64 } else { 0i64 },
                ])?;
            }
        }
        tx.commit()?;
        drop(conn);
        let _ = self.refresh_drive_node_count(drive_id);
        Ok(())
    }
}

impl BlockingReadDb {
    fn escape_fts5_trigram_query(kw: &str) -> String {
        format!("\"{}\"", kw.replace('"', "\"\""))
    }

    fn map_cloud_node_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CloudNode> {
        Ok(CloudNode {
            id: r.get(0)?,
            drive_id: r.get(1)?,
            parent_id: r.get(2)?,
            name: r.get(3)?,
            mime_type: r.get(4)?,
            is_dir: r.get::<_, i64>(5)? != 0,
            size: r.get(6)?,
            md5_checksum: r.get(7)?,
            modified_time: r.get(8)?,
            shortcut_target_id: r.get(9)?,
            shortcut_target_mime: r.get(10)?,
            trashed: r.get::<_, i64>(11)? != 0,
        })
    }

    /// Fast indexed search across `gd_nodes` inside a drive.
    /// `kind_filter`: "all" | "dir" | "video" | "subtitle" | "meta" | "image"
    pub fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            kw.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let cap_usize = limit.clamp(1, 500);
        let cap = cap_usize as i64;
        let dir_only = kind_filter == "dir";
        let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() || dir_only {
            cap
        } else {
            (cap * 4).min(2000)
        };
        const FTS5_BROAD_MATCH_THRESHOLD: i64 = 2000;
        let use_fts5 = self.inner.fts5_trigram_enabled
            && !dir_only
            && kw.chars().count() >= 3
            && !kw.contains('\0');

        let conn = self.read_conn();
        let fts_query = if use_fts5 {
            let candidate = Self::escape_fts5_trigram_query(kw);
            let mut probe_stmt = conn.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts WHERE name MATCH ?1 LIMIT 1 OFFSET ?2)",
            )?;
            let is_broad: bool =
                probe_stmt.query_row(params![&candidate, FTS5_BROAD_MATCH_THRESHOLD], |r| {
                    r.get::<_, i64>(0)
                })? != 0;
            if is_broad {
                None
            } else {
                Some(candidate)
            }
        } else {
            None
        };

        let nodes: Vec<CloudNode> = if let Some(fts_query) = fts_query {
            let sql = "SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                              g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                       FROM gd_nodes_fts f
                       CROSS JOIN gd_nodes g ON g.rowid = f.rowid
                       WHERE f.name MATCH ?1
                         AND g.drive_id = ?2 AND g.id != ?2 AND g.trashed = 0
                         AND g.name LIKE ?3 ESCAPE '\\'
                       ORDER BY g.is_dir DESC, g.name ASC
                       LIMIT ?4";
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(
                params![fts_query, drive_id, pattern, fetch_cap],
                Self::map_cloud_node_row,
            )?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        } else {
            let sql = if dir_only {
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0 AND is_dir = 1
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3"
            } else {
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3"
            };
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(
                params![drive_id, pattern, fetch_cap],
                Self::map_cloud_node_row,
            )?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };

        let video_exts = [
            ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb",
            ".webm",
        ];
        let sub_exts = [".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
        let img_exts = [".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
        let meta_exts = [".nfo", ".xml", ".json", ".txt"];

        let mut matched: Vec<CloudNode> = Vec::new();
        for n in nodes {
            let lower = n.name.to_lowercase();
            let keep = match kind_filter {
                "dir" => n.is_dir,
                "video" => !n.is_dir && video_exts.iter().any(|e| lower.ends_with(e)),
                "subtitle" => !n.is_dir && sub_exts.iter().any(|e| lower.ends_with(e)),
                "image" => !n.is_dir && img_exts.iter().any(|e| lower.ends_with(e)),
                "meta" => !n.is_dir && meta_exts.iter().any(|e| lower.ends_with(e)),
                _ => true,
            };
            if !keep {
                continue;
            }
            matched.push(n);
            if matched.len() >= cap_usize {
                break;
            }
        }

        let paths = Self::resolve_nodes_paths_on_conn(&conn, &matched)?;
        Ok(matched.into_iter().zip(paths).collect())
    }

    pub fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        const MAX_RETURNED_GROUPS: usize = 500;

        struct ReadSnapshotGuard<'a> {
            conn: &'a Connection,
            finished: bool,
        }
        impl<'a> ReadSnapshotGuard<'a> {
            fn begin(conn: &'a Connection) -> Result<Self> {
                conn.execute_batch("BEGIN DEFERRED")?;
                Ok(Self {
                    conn,
                    finished: false,
                })
            }
            fn commit(mut self) -> Result<()> {
                self.finished = true;
                self.conn.execute_batch("COMMIT")?;
                Ok(())
            }
        }
        impl Drop for ReadSnapshotGuard<'_> {
            fn drop(&mut self) {
                if !self.finished {
                    let _ = self.conn.execute_batch("ROLLBACK");
                }
            }
        }

        struct DuplicateMemberRow {
            id: String,
            mime_type: String,
            is_dir: bool,
            size: i64,
            md5_checksum: String,
            modified_time: i64,
            shortcut_target_id: String,
        }

        struct CandidateGroup {
            parent_id: String,
            name: String,
            is_dir: bool,
            conflict_kind: &'static str,
            prio: u8,
            count: usize,
            parent_path: String,
            members: Vec<DuplicateMemberRow>,
        }

        let is_zero_byte_member = |m: &DuplicateMemberRow| -> bool {
            !m.is_dir
                && m.size == 0
                && !m.mime_type.starts_with("application/vnd.google-apps.")
                && m.shortcut_target_id.is_empty()
        };

        let conn = self.read_conn();
        let tx_guard = ReadSnapshotGuard::begin(&conn)?;

        // 1. Standalone zero-byte files (mirrors is_truly_zero_byte_file)
        let standalone_zero_byte_files: usize = {
            let mut stmt = conn.prepare_cached(
                "SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1
                   AND trashed = 0
                   AND id != ?1
                   AND is_dir = 0
                   AND size = 0
                   AND shortcut_target_id = ''
                   AND mime_type NOT GLOB 'application/vnd.google-apps.*'",
            )?;
            let cnt: i64 = stmt.query_row(params![drive_id], |r| r.get(0))?;
            cnt.max(0) as usize
        };

        // 2. Empty directories (active non-root directories with no active file anywhere in subtree).
        // UNION deduplicates visited directory IDs, guaranteeing termination even on cyclic parent_id rows.
        let empty_dirs: usize = {
            let mut stmt = conn.prepare_cached(
                "WITH RECURSIVE non_empty(id) AS (
                    SELECT DISTINCT parent_id
                    FROM gd_nodes
                    WHERE drive_id = ?1
                      AND trashed = 0
                      AND id != ?1
                      AND is_dir = 0
                      AND parent_id != ''
                    UNION
                    SELECT g.parent_id
                    FROM non_empty ne
                    CROSS JOIN gd_nodes g ON g.id = ne.id
                    WHERE g.drive_id = ?1
                      AND g.trashed = 0
                      AND g.is_dir = 1
                      AND g.id != ?1
                      AND g.parent_id != ''
                 )
                 SELECT COUNT(*)
                 FROM gd_nodes d
                 LEFT JOIN non_empty ne ON ne.id = d.id
                 WHERE d.drive_id = ?1
                   AND d.trashed = 0
                   AND d.is_dir = 1
                   AND d.id != ?1
                   AND ne.id IS NULL",
            )?;
            let cnt: i64 = stmt.query_row(params![drive_id], |r| r.get(0))?;
            cnt.max(0) as usize
        };

        // 3. Query only member rows belonging to duplicate sibling groups (COUNT(*) > 1).
        let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
        {
            let mut stmt = conn.prepare_cached(
                "WITH dup_groups AS (
                    SELECT parent_id, name, is_dir
                    FROM gd_nodes
                    WHERE drive_id = ?1 AND trashed = 0 AND id != ?1
                    GROUP BY parent_id, name, is_dir
                    HAVING COUNT(*) > 1
                 )
                 SELECT g.id, g.parent_id, g.name, g.mime_type, g.is_dir,
                        g.size, g.md5_checksum, g.modified_time, g.shortcut_target_id
                 FROM dup_groups d
                 CROSS JOIN gd_nodes g INDEXED BY idx_nodes_drive_active_parent_name_dir
                   ON g.drive_id = ?1
                  AND g.trashed = 0
                  AND g.id != ?1
                  AND g.parent_id = d.parent_id
                  AND g.name = d.name
                  AND g.is_dir = d.is_dir",
            )?;
            let rows = stmt.query_map(params![drive_id], |r| {
                let id: String = r.get(0)?;
                let parent_id: String = r.get(1)?;
                let name: String = r.get(2)?;
                let mime_type: String = r.get(3)?;
                let is_dir = r.get::<_, i64>(4)? != 0;
                let size: i64 = r.get(5)?;
                let md5_checksum: String = r.get(6)?;
                let modified_time: i64 = r.get(7)?;
                let shortcut_target_id: String = r.get(8)?;
                Ok((
                    parent_id,
                    name,
                    is_dir,
                    DuplicateMemberRow {
                        id,
                        mime_type,
                        is_dir,
                        size,
                        md5_checksum,
                        modified_time,
                        shortcut_target_id,
                    },
                ))
            })?;
            for row in rows {
                let (parent_id, name, is_dir, member) = row?;
                grouped
                    .entry((parent_id, name, is_dir))
                    .or_default()
                    .push(member);
            }
        }

        let mut summary = DriveDuplicatesSummary {
            account_read_only,
            standalone_zero_byte_files,
            empty_dirs,
            ..Default::default()
        };

        // 4. Classify matched groups and compute exact summary totals.
        let mut candidates: Vec<CandidateGroup> = Vec::with_capacity(grouped.len());
        for ((parent_id, name, is_dir), members) in grouped {
            if members.len() <= 1 {
                continue;
            }
            let (conflict_kind, prio) = if is_dir {
                summary.duplicate_dir_groups += 1;
                ("dir_duplicate", 0u8)
            } else {
                let has_zero = members.iter().any(&is_zero_byte_member);
                if has_zero {
                    summary.duplicate_file_zero_groups += 1;
                    ("file_has_zero_byte", 2u8)
                } else {
                    let first_size = members[0].size;
                    let same_size = members.iter().all(|n| n.size == first_size);
                    let first_md5 = members
                        .iter()
                        .map(|n| n.md5_checksum.as_str())
                        .find(|m| !m.is_empty())
                        .unwrap_or("");
                    let same_md5 = first_md5.is_empty()
                        || members
                            .iter()
                            .all(|n| n.md5_checksum.is_empty() || n.md5_checksum == first_md5);
                    if same_size && same_md5 {
                        summary.duplicate_file_identical_groups += 1;
                        ("file_identical", 3u8)
                    } else {
                        summary.duplicate_file_mismatch_groups += 1;
                        ("file_size_mismatch", 1u8)
                    }
                }
            };

            let count = members.len();
            candidates.push(CandidateGroup {
                parent_id,
                name,
                is_dir,
                conflict_kind,
                prio,
                count,
                parent_path: String::new(),
                members,
            });
        }

        summary.total_duplicate_groups = candidates.len();

        // When more than MAX_RETURNED_GROUPS exist, prune groups strictly below the
        // 500th (prio, count DESC) cutoff before resolving parent paths so we still
        // preserve exact tie-breaking by (parent_path, name) while bounding path lookups.
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.select_nth_unstable_by(MAX_RETURNED_GROUPS - 1, |a, b| {
                a.prio.cmp(&b.prio).then_with(|| b.count.cmp(&a.count))
            });
            let cutoff_prio = candidates[MAX_RETURNED_GROUPS - 1].prio;
            let cutoff_count = candidates[MAX_RETURNED_GROUPS - 1].count;
            candidates.retain(|g| {
                g.prio
                    .cmp(&cutoff_prio)
                    .then_with(|| cutoff_count.cmp(&g.count))
                    != std::cmp::Ordering::Greater
            });
        }

        // 5. Resolve parent_path only for unique parent IDs of surviving duplicate groups
        // using the shared cached ancestor path resolver.
        {
            let mut path_cache: HashMap<String, Option<String>> = HashMap::new();
            let mut ancestor_stmt = conn.prepare_cached(
                "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
            )?;
            type NodeAncestorRow = (String, String, String, String, bool);
            let mut fetch_node = |id: &str| -> Result<Option<NodeAncestorRow>> {
                let row = ancestor_stmt
                    .query_row(params![id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, i64>(4)? != 0,
                        ))
                    })
                    .optional()?;
                Ok(row.filter(|(_, node_drive_id, _, _, _)| node_drive_id == drive_id))
            };

            for group in &mut candidates {
                let resolved = Self::resolve_ancestor_path_cached(
                    &group.parent_id,
                    &mut path_cache,
                    &mut fetch_node,
                )?;
                group.parent_path =
                    resolved.unwrap_or_else(|| format!("/_unresolved/{}", group.parent_id));
            }
        }

        // 6. Final priority ordering and truncation to 500 groups.
        candidates.sort_by(|a, b| {
            a.prio
                .cmp(&b.prio)
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.parent_path.cmp(&b.parent_path))
                .then_with(|| a.name.cmp(&b.name))
        });
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.truncate(MAX_RETURNED_GROUPS);
        }

        // 7. Fetch direct child counts only for duplicate directory IDs in the returned groups.
        let mut dir_child_counts: HashMap<String, usize> = HashMap::new();
        {
            let mut child_cnt_stmt = conn.prepare_cached(
                "SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0 AND id != ?1",
            )?;
            for group in &candidates {
                if !group.is_dir {
                    continue;
                }
                for m in &group.members {
                    if !dir_child_counts.contains_key(&m.id) {
                        let cnt: i64 =
                            child_cnt_stmt.query_row(params![drive_id, &m.id], |r| r.get(0))?;
                        dir_child_counts.insert(m.id.clone(), cnt.max(0) as usize);
                    }
                }
            }
        }

        tx_guard.commit()?;

        // 8. Sort members within each returned group and materialize final response structs.
        let mut out_groups: Vec<DuplicateSiblingGroup> = Vec::with_capacity(candidates.len());
        for mut group in candidates {
            if group.is_dir {
                group.members.sort_by(|a, b| {
                    let ca = dir_child_counts.get(&a.id).copied().unwrap_or(0);
                    let cb = dir_child_counts.get(&b.id).copied().unwrap_or(0);
                    cb.cmp(&ca)
                        .then_with(|| b.modified_time.cmp(&a.modified_time))
                        .then_with(|| a.id.cmp(&b.id))
                });
            } else {
                group.members.sort_by(|a, b| {
                    b.size
                        .cmp(&a.size)
                        .then_with(|| b.modified_time.cmp(&a.modified_time))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }

            let node_ids: Vec<String> = group.members.iter().map(|n| n.id.clone()).collect();
            let briefs: Vec<DuplicateNodeBrief> = group
                .members
                .into_iter()
                .map(|n| {
                    let child_count = if n.is_dir {
                        dir_child_counts.get(&n.id).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    DuplicateNodeBrief {
                        id: n.id,
                        size: n.size,
                        md5_checksum: n.md5_checksum,
                        modified_time: n.modified_time,
                        mime_type: n.mime_type,
                        child_count,
                    }
                })
                .collect();

            out_groups.push(DuplicateSiblingGroup {
                drive_id: drive_id.to_string(),
                parent_id: group.parent_id,
                parent_path: group.parent_path,
                name: group.name,
                is_dir: group.is_dir,
                count: briefs.len(),
                node_ids,
                conflict_kind: group.conflict_kind.to_string(),
                nodes: briefs,
            });
        }

        summary.groups = out_groups;
        Ok(summary)
    }
}

impl BlockingWriteDb {
    pub fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
             VALUES (?1, ?2, ?3)",
            params![file_id, md5_checksum, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn record_self_uploads_and_upsert_nodes(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        let uploaded_at = Utc::now().timestamp();
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut self_up_stmt = tx.prepare(
                "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            let mut upsert_stmt = tx.prepare(
                "INSERT OR REPLACE INTO gd_nodes (
                    id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for n in nodes {
                self_up_stmt.execute(params![n.id, n.md5_checksum, uploaded_at])?;
                upsert_stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let conn = self.read_conn();
        let stored: Option<String> = conn
            .query_row(
                "SELECT md5_checksum FROM self_uploads WHERE file_id = ?1",
                params![file_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(stored
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false))
    }

    /// Batch-loads stored MD5 checksums from `self_uploads` for the given `file_ids`
    /// using chunked `IN (...)` queries (`<= 500` IDs per query).
    pub fn get_self_upload_md5s_batch(&self, file_ids: &[&str]) -> Result<HashMap<String, String>> {
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn();
        let mut out = HashMap::new();
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT file_id, md5_checksum FROM self_uploads WHERE file_id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter().copied()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (fid, md5) = row?;
                out.insert(fid, md5);
            }
        }
        Ok(out)
    }

    pub fn is_self_upload_match(
        stored_md5s: &HashMap<String, String>,
        file_id: &str,
        md5_checksum: &str,
    ) -> bool {
        stored_md5s
            .get(file_id)
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false)
    }

    pub fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT json FROM sync_tasks ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(t) = serde_json::from_str::<SyncTask>(&r?) {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn get_task(&self, id: &str) -> Result<Option<SyncTask>> {
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM sync_tasks WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }
}

impl BlockingWriteDb {
    pub fn upsert_task(&self, task: &SyncTask) -> Result<()> {
        let s = serde_json::to_string(task)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params![task.id, s],
        )?;
        Ok(())
    }

    pub fn delete_task(&self, id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute("DELETE FROM sync_tasks WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let mut norm_strms = batch.delete_strm_paths.clone();
        norm_strms.sort();
        let mut norm_dirs = batch.delete_folder_paths.clone();
        norm_dirs.sort();
        let s = serde_json::to_string(batch)?;

        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        // Deduplicate identical pending batches for the same task and paths
        let mut duplicate_ids: Vec<String> = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT id, json FROM pending_approvals")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows.flatten() {
                if let Ok(existing) = serde_json::from_str::<PendingApprovalBatch>(&row.1) {
                    if existing.task_id == batch.task_id {
                        let mut ex_strms = existing.delete_strm_paths;
                        ex_strms.sort();
                        let mut ex_dirs = existing.delete_folder_paths;
                        ex_dirs.sort();
                        if ex_strms == norm_strms && ex_dirs == norm_dirs {
                            duplicate_ids.push(row.0);
                        }
                    }
                }
            }
        }
        for old_id in duplicate_ids {
            tx.execute(
                "DELETE FROM pending_approvals WHERE id = ?1",
                params![old_id],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params![batch.id, s],
        )?;
        tx.commit()?;
        let pending_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))
            .unwrap_or(0);
        crate::metrics::set_pending_approval_batches(pending_count.max(0) as usize);
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT json FROM pending_approvals ORDER BY rowid DESC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(b) = serde_json::from_str::<PendingApprovalBatch>(&r?) {
                out.push(b);
            }
        }
        Ok(out)
    }
    pub fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM pending_approvals WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }
}

impl BlockingWriteDb {
    pub fn take_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let conn = self.lock_writer();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM pending_approvals WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if raw.is_some() {
            conn.execute("DELETE FROM pending_approvals WHERE id = ?1", params![id])?;
            let pending_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))
                .unwrap_or(0);
            crate::metrics::set_pending_approval_batches(pending_count.max(0) as usize);
        }
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let s = serde_json::to_string(stats)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            params![Utc::now().to_rfc3339(), stats.task_id, s],
        )?;
        conn.execute(
            "DELETE FROM sync_history WHERE id NOT IN (
                SELECT id FROM sync_history ORDER BY id DESC LIMIT 500
            )",
            [],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.count_completed_runs_at(Utc::now())
    }

    pub(crate) fn count_completed_runs_at(&self, now: DateTime<Utc>) -> Result<(usize, usize)> {
        let conn = self.read_conn();
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM sync_history", [], |r| r.get(0))?;
        let (day_start, next_day_start) = utc_day_bounds(now);
        let today: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
            params![day_start, next_day_start],
            |r| r.get(0),
        )?;
        Ok((today as usize, total as usize))
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        let conn = self.read_conn();
        let mut stmt =
            conn.prepare("SELECT created_at, json FROM sync_history ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (ts, js) = r?;
            if let Ok(st) = serde_json::from_str::<SyncExecutionStats>(&js) {
                out.push((ts, st));
            }
        }
        Ok(out)
    }

    // ---------------- Workflows & Runs ----------------
    pub fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT json FROM workflows ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(wf) = serde_json::from_str::<WorkflowDefinition>(&r?) {
                out.push(wf);
            }
        }
        Ok(out)
    }

    pub fn get_workflow(&self, id: &str) -> Result<Option<WorkflowDefinition>> {
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM workflows WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }
}

impl BlockingWriteDb {
    pub fn upsert_workflow(&self, wf: &WorkflowDefinition) -> Result<()> {
        let s = serde_json::to_string(wf)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO workflows (id, json) VALUES (?1, ?2)",
            params![wf.id, s],
        )?;
        Ok(())
    }

    pub fn delete_workflow(&self, id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "DELETE FROM workflow_runs WHERE workflow_id = ?1",
            params![id],
        )?;
        conn.execute("DELETE FROM workflows WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn append_workflow_run(&self, run: &WorkflowRunRecord) -> Result<()> {
        let s = serde_json::to_string(run)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params![run.id, run.workflow_id, run.started_at.to_rfc3339(), s],
        )?;
        conn.execute(
            "DELETE FROM workflow_runs WHERE id NOT IN (
                SELECT id FROM workflow_runs ORDER BY created_at DESC LIMIT 300
            )",
            [],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT json FROM workflow_runs WHERE workflow_id = ?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![workflow_id, limit as i64], |r| {
            r.get::<_, String>(0)
        })?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(rec) = serde_json::from_str::<WorkflowRunRecord>(&r?) {
                out.push(rec);
            }
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO media_activity (
                    created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for rec in records {
                stmt.execute(params![
                    rec.created_at,
                    rec.task_id,
                    rec.task_name,
                    rec.action,
                    rec.media_title,
                    rec.episode_label,
                    rec.file_name,
                    rec.rel_path,
                    rec.file_size,
                    rec.meta_gc_count as i64,
                ])?;
            }
        }
        tx.execute(
            "DELETE FROM media_activity WHERE id NOT IN (
                SELECT id FROM media_activity ORDER BY id DESC LIMIT 600
            )",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        if actions.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = actions.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
             FROM media_activity
             WHERE action IN ({})
             ORDER BY id DESC LIMIT ?",
            placeholders
        );
        let conn = self.read_conn();
        let mut stmt = conn.prepare(&sql)?;
        let mut param_vals: Vec<rusqlite::types::Value> = actions
            .iter()
            .map(|a| rusqlite::types::Value::Text((*a).to_string()))
            .collect();
        param_vals.push(rusqlite::types::Value::Integer(limit as i64));
        let rows = stmt.query_map(rusqlite::params_from_iter(param_vals), |r| {
            Ok(MediaActivityRecord {
                id: r.get(0)?,
                created_at: r.get(1)?,
                task_id: r.get(2)?,
                task_name: r.get(3)?,
                action: r.get(4)?,
                media_title: r.get(5)?,
                episode_label: r.get(6)?,
                file_name: r.get(7)?,
                rel_path: r.get(8)?,
                file_size: r.get(9)?,
                meta_gc_count: r.get::<_, i64>(10)?.max(0) as usize,
                poster_url: None,
                emby_web_url: None,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.count_today_media_activities_at(Utc::now())
    }

    pub(crate) fn count_today_media_activities_at(
        &self,
        now: DateTime<Utc>,
    ) -> Result<(usize, usize)> {
        let conn = self.read_conn();
        let (day_start, next_day_start) = utc_day_bounds(now);
        let (added, deleted): (i64, i64) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
             FROM media_activity
             WHERE created_at >= ?1 AND created_at < ?2",
            params![day_start, next_day_start],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((added as usize, deleted as usize))
    }
}

/// Async semaphore-gated facade for single-operation SQLite queries and mutations.
///
/// Reader operations acquire a permit from `reader_sem` (`READER_POOL_SIZE` permits) before
/// dispatching to `tokio::task::spawn_blocking`. Writer operations acquire the single permit
/// from `writer_sem` before dispatching so contending writers suspend asynchronously without
/// parking Tokio worker threads or occupying extra blocking threads.
#[allow(dead_code)]
impl Database {
    pub async fn reload_config(&self) -> Result<AppConfig> {
        self.run_blocking(|db| db.reload_config()).await
    }

    pub async fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let cfg = cfg.clone();
        self.run_blocking_write(move |db| db.save_config(&cfg))
            .await
    }

    pub async fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        self.run_blocking(move |db| db.get_kv(&key)).await
    }

    pub async fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let key = key.to_string();
        let val = val.to_string();
        self.run_blocking_write(move |db| db.set_kv(&key, &val))
            .await
    }

    pub async fn list_accounts(&self) -> Result<Vec<GoogleAccount>> {
        self.run_blocking(|db| db.list_accounts()).await
    }

    pub async fn get_account(&self, id: &str) -> Result<Option<GoogleAccount>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_account(&id)).await
    }

    pub async fn get_accounts_by_ids(
        &self,
        ids: &[String],
    ) -> Result<HashMap<String, GoogleAccount>> {
        let ids = ids.to_vec();
        self.run_blocking(move |db| db.get_accounts_by_ids(&ids))
            .await
    }

    pub async fn upsert_account(&self, acc: &GoogleAccount) -> Result<()> {
        let acc = acc.clone();
        self.run_blocking_write(move |db| db.upsert_account(&acc))
            .await
    }

    pub async fn delete_account(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_account(&id))
            .await
    }

    pub async fn list_pools(&self) -> Result<Vec<AccountPool>> {
        self.run_blocking(|db| db.list_pools()).await
    }

    pub async fn get_pool(&self, id: &str) -> Result<Option<AccountPool>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_pool(&id)).await
    }

    pub async fn upsert_pool(&self, pool: &AccountPool) -> Result<()> {
        let pool = pool.clone();
        self.run_blocking_write(move |db| db.upsert_pool(&pool))
            .await
    }

    pub async fn delete_pool(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_pool(&id)).await
    }

    pub async fn upsert_account_drive_role(&self, r: &AccountDriveRole) -> Result<()> {
        let r = r.clone();
        self.run_blocking_write(move |db| db.upsert_account_drive_role(&r))
            .await
    }

    pub async fn list_account_drive_roles(&self) -> Result<Vec<AccountDriveRole>> {
        self.run_blocking(|db| db.list_account_drive_roles()).await
    }

    pub async fn list_account_drive_roles_for_drive(
        &self,
        drive_id: &str,
    ) -> Result<HashMap<String, AccountDriveRole>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.list_account_drive_roles_for_drive(&drive_id))
            .await
    }

    pub async fn list_drives(&self) -> Result<Vec<DriveRecord>> {
        self.run_blocking(|db| db.list_drives()).await
    }

    pub async fn get_drive(&self, drive_id: &str) -> Result<Option<DriveRecord>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.get_drive(&drive_id)).await
    }

    pub async fn find_drive_by_channel(&self, channel_id: &str) -> Result<Option<DriveRecord>> {
        let channel_id = channel_id.to_string();
        self.run_blocking(move |db| db.find_drive_by_channel(&channel_id))
            .await
    }

    pub async fn upsert_drive(&self, d: &DriveRecord) -> Result<()> {
        let d = d.clone();
        self.run_blocking_write(move |db| db.upsert_drive(&d)).await
    }

    pub async fn save_drive_calibrated_concurrency(
        &self,
        drive_id: &str,
        concurrency: usize,
        finalized: bool,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| {
            db.save_drive_calibrated_concurrency(&drive_id, concurrency, finalized)
        })
        .await
    }

    pub async fn reset_drive_calibration(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.reset_drive_calibration(&drive_id))
            .await
    }

    pub async fn update_drive_watch_channel(
        &self,
        drive_id: &str,
        watch_channel_id: &str,
        watch_resource_id: &str,
        watch_expiration: Option<i64>,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let watch_channel_id = watch_channel_id.to_string();
        let watch_resource_id = watch_resource_id.to_string();
        self.run_blocking_write(move |db| {
            db.update_drive_watch_channel(
                &drive_id,
                &watch_channel_id,
                &watch_resource_id,
                watch_expiration,
            )
        })
        .await
    }

    pub async fn delete_drive(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.delete_drive(&drive_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        let drive = drive.clone();
        let nodes = nodes.to_vec();
        self.run_blocking_write(move |db| db.replace_drive_tree(&drive, &nodes))
            .await
    }

    pub async fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_node(&id)).await
    }

    pub async fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.resolve_node_path(&id)).await
    }

    pub async fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        let n = n.clone();
        self.run_blocking_write(move |db| db.upsert_node(&n)).await
    }

    pub async fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking_write(move |db| db.delete_node_subtree(&folder_id))
            .await
    }

    pub async fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        self.run_blocking_write(move |db| db.delete_single_node(&file_id))
            .await
    }

    pub async fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_parent_id = new_parent_id.to_string();
        self.run_blocking_write(move |db| db.update_node_parent(&file_id, &new_parent_id))
            .await
    }

    pub async fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_name = new_name.to_string();
        self.run_blocking_write(move |db| db.update_node_name(&file_id, &new_name))
            .await
    }

    pub async fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_node_count(&drive_id))
            .await
    }

    pub async fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.list_all_drive_nodes(&drive_id))
            .await
    }

    pub async fn refresh_drive_stats_and_token(
        &self,
        drive_id: &str,
        new_token: &str,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let new_token = new_token.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_stats_and_token(&drive_id, &new_token))
            .await
    }

    #[allow(dead_code)]
    pub async fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let upserts = upserts.to_vec();
        let deleted_dir_ids = deleted_dir_ids.to_vec();
        let deleted_file_ids = deleted_file_ids.to_vec();
        let new_token = new_token.map(str::to_string);
        self.run_blocking_write(move |db| {
            db.commit_incremental_batch(
                &drive_id,
                &upserts,
                &deleted_dir_ids,
                &deleted_file_ids,
                new_token.as_deref(),
            )
        })
        .await
    }

    pub async fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking(move |db| db.count_subtree_files(&folder_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        self.run_blocking(move |db| db.list_siblings_by_name(&drive_id, &parent_id, &name))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.list_direct_children_alive(&drive_id, &parent_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        let excluded_id = excluded_id.to_string();
        self.run_blocking(move |db| {
            db.find_surviving_sibling(&drive_id, &parent_id, &name, &excluded_id)
        })
        .await
    }

    pub async fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let root_folder_id = root_folder_id.to_string();
        self.run_blocking(move |db| db.list_subtree_files_with_rel_path(&drive_id, &root_folder_id))
            .await
    }

    pub async fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let drive_id = drive_id.to_string();
        let cloud_path = cloud_path.to_string();
        self.run_blocking(move |db| db.find_folder_id_by_path(&drive_id, &cloud_path))
            .await
    }

    pub async fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.browse_children(&drive_id, &parent_id))
            .await
    }

    pub async fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let live_children = live_children.to_vec();
        self.run_blocking_write(move |db| {
            db.replace_folder_direct_children(&drive_id, &parent_id, &live_children)
        })
        .await
    }

    pub async fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let keyword = keyword.to_string();
        let kind_filter = kind_filter.to_string();
        self.run_blocking(move |db| db.search_drive_nodes(&drive_id, &keyword, &kind_filter, limit))
            .await
    }

    #[allow(dead_code)]
    pub async fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| {
            db.inspect_duplicate_siblings_summary(&drive_id, account_read_only)
        })
        .await
    }

    pub async fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking_write(move |db| db.record_self_upload(&file_id, &md5_checksum))
            .await
    }

    pub async fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking(move |db| db.is_self_upload(&file_id, &md5_checksum))
            .await
    }

    pub async fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        self.run_blocking(|db| db.list_tasks()).await
    }

    pub async fn get_task(&self, id: &str) -> Result<Option<SyncTask>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_task(&id)).await
    }

    pub async fn upsert_task(&self, task: &SyncTask) -> Result<()> {
        let task = task.clone();
        self.run_blocking_write(move |db| db.upsert_task(&task))
            .await
    }

    pub async fn delete_task(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_task(&id)).await
    }

    pub async fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.save_pending_approval(&batch))
            .await
    }

    pub async fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        self.run_blocking(|db| db.list_pending_approvals()).await
    }

    pub async fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_pending_approval(&id))
            .await
    }

    pub async fn take_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.take_pending_approval(&id))
            .await
    }

    pub async fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let stats = stats.clone();
        self.run_blocking_write(move |db| db.append_history(&stats))
            .await
    }

    pub async fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_completed_runs()).await
    }

    pub async fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        self.run_blocking(move |db| db.list_history(limit)).await
    }

    pub async fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        self.run_blocking(|db| db.list_workflows()).await
    }

    pub async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowDefinition>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_workflow(&id)).await
    }

    pub async fn upsert_workflow(&self, wf: &WorkflowDefinition) -> Result<()> {
        let wf = wf.clone();
        self.run_blocking_write(move |db| db.upsert_workflow(&wf))
            .await
    }

    pub async fn delete_workflow(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_workflow(&id))
            .await
    }

    #[allow(dead_code)]
    pub async fn append_workflow_run(&self, run: &WorkflowRunRecord) -> Result<()> {
        let run = run.clone();
        self.run_blocking_write(move |db| db.append_workflow_run(&run))
            .await
    }

    pub async fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        let workflow_id = workflow_id.to_string();
        self.run_blocking(move |db| db.list_workflow_runs(&workflow_id, limit))
            .await
    }

    pub async fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        let records = records.to_vec();
        self.run_blocking_write(move |db| db.append_media_activities(&records))
            .await
    }

    pub async fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        let actions: Vec<String> = actions.iter().map(|s| (*s).to_string()).collect();
        self.run_blocking(move |db| {
            let refs: Vec<&str> = actions.iter().map(String::as_str).collect();
            db.list_media_activities(&refs, limit)
        })
        .await
    }

    pub async fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_today_media_activities())
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::TransactionBehavior;
    use std::time::Duration;
    use tempfile::TempDir;

    fn sample_drive(id: &str, name: &str) -> DriveRecord {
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

    fn sample_node(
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

    #[test]
    fn test_save_config_immediately_updates_cached_load_config() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("cfg_cache.db");
        let db = Database::open(&db_path).unwrap().blocking();

        let mut cfg = db.load_config().unwrap();
        assert!(cfg.auth.enabled);
        assert!(is_password_hashed(&cfg.auth.password));
        assert_ne!(cfg.auth.password, "admin123");
        cfg.auth.username = "operator".to_string();
        cfg.auth.api_token = "tok_secret_123".to_string();
        cfg.server.gd_webhook_path = "/custom-hook".to_string();

        db.save_config(&cfg).unwrap();

        // Immediate in-memory cache update (even while writer mutex is held).
        let _writer_guard = db.inner.writer.lock();
        let loaded = db.load_config().unwrap();
        assert!(loaded.auth.enabled);
        assert_eq!(loaded.auth.username, "operator");
        assert_eq!(loaded.auth.api_token, "tok_secret_123");
        assert_eq!(loaded.server.gd_webhook_path, "/custom-hook");
        drop(_writer_guard);

        // Verify persisted to SQLite on reopen.
        let reopened = Database::open(&db_path).unwrap();
        let loaded_reopened = reopened.load_config().unwrap();
        assert!(loaded_reopened.auth.enabled);
        assert_eq!(loaded_reopened.auth.username, "operator");
        assert_eq!(loaded_reopened.server.gd_webhook_path, "/custom-hook");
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
    fn test_list_subtree_files_with_rel_path_sanitizes_traversal_segments() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("subtree_sanitize.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_sec", "SecDrive");
        db.upsert_drive(&drive).unwrap();

        let nodes = vec![
            CloudNode {
                id: "node-bs".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: r"..\canary_escape_bs.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dd".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dd".into(),
                drive_id: "drv_sec".into(),
                parent_id: "dir-dd".into(),
                name: "canary_escape_dd.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dot".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: ".".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dot".into(),
                drive_id: "drv_sec".into(),
                parent_id: "dir-dot".into(),
                name: "dot_child.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.replace_drive_tree(&drive, &nodes).unwrap();

        let sub = db
            .list_subtree_files_with_rel_path("drv_sec", "drv_sec")
            .unwrap();
        let find_rel = |id: &str| {
            sub.iter()
                .find(|(n, _)| n.id == id)
                .map(|(_, rel)| rel.clone())
                .unwrap()
        };
        assert_eq!(find_rel("node-bs"), "..\u{FF3C}canary_escape_bs.mkv");
        assert_eq!(find_rel("node-dd"), "\u{FF0E}\u{FF0E}/canary_escape_dd.mkv");
        assert_eq!(find_rel("node-dot"), "\u{FF0E}/dot_child.mkv");
    }

    #[test]
    fn test_corrupt_config_json_propagates_error_instead_of_default() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("corrupt_cfg.db");
        let db = Database::open(&db_path).unwrap().blocking();

        // Corrupting the persisted config directly in SQLite must cause load_config() and reload_config() to fail closed.
        db.corrupt_kv_for_test("config", "{not valid json").unwrap();
        assert!(db.load_config().is_err());
        assert!(db.reload_config().is_err());

        // Reopening a DB with corrupt config JSON must also return an error instead of resetting defaults.
        drop(db);
        assert!(Database::open(&db_path).is_err());
    }

    fn reference_baseline_search(
        db: &BlockingReadDb,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            kw.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let cap = limit.clamp(1, 500) as i64;
        let conn = db.read_conn();
        let nodes: Vec<CloudNode> = {
            let mut stmt = conn.prepare(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3",
            )?;
            let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() {
                cap
            } else {
                (cap * 4).min(2000)
            };
            let rows = stmt.query_map(
                params![drive_id, pattern, fetch_cap],
                BlockingReadDb::map_cloud_node_row,
            )?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };

        let video_exts = [
            ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb",
            ".webm",
        ];
        let sub_exts = [".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
        let img_exts = [".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
        let meta_exts = [".nfo", ".xml", ".json", ".txt"];

        let mut out = Vec::new();
        for n in nodes {
            let lower = n.name.to_lowercase();
            let keep = match kind_filter {
                "dir" => n.is_dir,
                "video" => !n.is_dir && video_exts.iter().any(|e| lower.ends_with(e)),
                "subtitle" => !n.is_dir && sub_exts.iter().any(|e| lower.ends_with(e)),
                "image" => !n.is_dir && img_exts.iter().any(|e| lower.ends_with(e)),
                "meta" => !n.is_dir && meta_exts.iter().any(|e| lower.ends_with(e)),
                _ => true,
            };
            if !keep {
                continue;
            }
            let full_path = BlockingReadDb::resolve_node_path_on_conn(&conn, &n.id)?
                .unwrap_or_else(|| format!("/{}", n.name));
            out.push((n, full_path));
            if out.len() >= limit.clamp(1, 500) {
                break;
            }
        }
        Ok(out)
    }

    fn assert_fts5_integrity(db: &BlockingReadDb) {
        let conn = db.inner.writer.lock();
        conn.execute(
            "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('integrity-check')",
            [],
        )
        .expect("FTS5 integrity-check must succeed");
    }

    fn assert_fts5_triggers_present(db: &BlockingReadDb) {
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

    fn make_bulk_nodes(drive_id: &str, prefix: &str, count: usize) -> Vec<CloudNode> {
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

    #[test]
    fn test_fts5_bulk_rebuild_thresholds() {
        // replace_drive_tree: requires existing + incoming >= 256 and total_after <= changed * 3
        assert!(!should_use_bulk_fts5_rebuild_for_replace(0, 255, 0));
        assert!(should_use_bulk_fts5_rebuild_for_replace(0, 256, 0));
        assert!(should_use_bulk_fts5_rebuild_for_replace(128, 128, 128));
        // Multi-drive: small drive (260 incoming, 0 existing) inside large library (1200 existing)
        // total_after = 1200 + 260 + 1 = 1461 > 260 * 3 = 780 -> stay on active triggers
        assert!(!should_use_bulk_fts5_rebuild_for_replace(0, 260, 1200));
        // Multi-drive: dominant drive (1000 incoming, 0 existing) alongside 500 other nodes
        // total_after = 500 + 1000 + 1 = 1501 <= 1000 * 3 = 3000 -> use bulk rebuild
        assert!(should_use_bulk_fts5_rebuild_for_replace(0, 1000, 500));

        // delete_drive: requires existing >= 256 and remaining * 2 <= existing
        assert!(!should_use_bulk_fts5_rebuild_for_delete(255, 255));
        assert!(should_use_bulk_fts5_rebuild_for_delete(256, 256));
        // Multi-drive: deleting 260 nodes when 1200 remain -> 1200 * 2 > 260 -> stay on triggers
        assert!(!should_use_bulk_fts5_rebuild_for_delete(260, 1460));
        // Multi-drive: deleting 1000 nodes when 500 remain -> 500 * 2 <= 1000 -> use bulk rebuild
        assert!(should_use_bulk_fts5_rebuild_for_delete(1000, 1500));
        assert!(!should_use_bulk_fts5_rebuild_for_delete(1000, 1501));
    }

    #[test]
    fn test_fts5_bulk_rebuild_replace_and_delete_single_and_multi_drive() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fts5_bulk_rebuild.db"))
            .unwrap()
            .blocking();
        assert!(db.inner.fts5_trigram_enabled);

        // 1. Single-drive bulk replace (>= 256 rows -> bulk rebuild path)
        let drv_single = sample_drive("drv_single", "SingleDrive");
        db.upsert_drive(&drv_single).unwrap();
        let single_nodes_v1 = make_bulk_nodes("drv_single", "Alpha", 300);
        db.replace_drive_tree(&drv_single, &single_nodes_v1)
            .unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_single", "AlphaEpisode_0299", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Replace again with new names (existing=301, incoming=300 -> bulk rebuild path)
        let single_nodes_v2 = make_bulk_nodes("drv_single", "Bravo", 300);
        db.replace_drive_tree(&drv_single, &single_nodes_v2)
            .unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_single", "AlphaEpisode_0299", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_single", "BravoEpisode_0150", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Incremental mutation after bulk rebuild confirms recreated triggers are active.
        db.upsert_node(&sample_node(
            "drv_single_inc",
            "drv_single",
            "drv_single_dir",
            "CharlieIncremental.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv_single", "CharlieIncremental", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // Single-drive bulk delete (>= 256 rows, remaining=0 -> bulk rebuild path)
        db.delete_drive("drv_single").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_single", "BravoEpisode", "all", 10)
            .unwrap()
            .is_empty());

        // 2. Multi-drive fixture: large drive + small drive
        let drv_big = sample_drive("drv_big", "BigDrive");
        let drv_small = sample_drive("drv_small", "SmallDrive");
        db.upsert_drive(&drv_big).unwrap();
        db.upsert_drive(&drv_small).unwrap();

        let big_nodes = make_bulk_nodes("drv_big", "BigShow", 1200);
        db.replace_drive_tree(&drv_big, &big_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);

        // Small drive (>= 256 rows, but total_after=1462 > 260*3=780 -> keeps active triggers)
        let small_nodes = make_bulk_nodes("drv_small", "SmallShow", 260);
        db.replace_drive_tree(&drv_small, &small_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_small", "SmallShowEpisode_0259", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.search_drive_nodes("drv_big", "BigShowEpisode_1199", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Deleting small drive while big drive remains (remaining*2 > existing -> active triggers)
        db.delete_drive("drv_small").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_small", "SmallShowEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_big", "BigShowEpisode_0500", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Re-add small drive, then delete big drive (remaining=261, existing=1201, 522 <= 1201 -> bulk rebuild)
        db.upsert_drive(&drv_small).unwrap();
        db.replace_drive_tree(&drv_small, &small_nodes).unwrap();
        db.delete_drive("drv_big").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_big", "BigShowEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_small", "SmallShowEpisode_0100", "all", 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_fts5_bulk_rebuild_rollback_restores_triggers_and_integrity() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fts5_bulk_rollback.db"))
            .unwrap()
            .blocking();
        assert!(db.inner.fts5_trigram_enabled);

        let drive = sample_drive("drv_rb", "RollbackDrive");
        db.upsert_drive(&drive).unwrap();
        let initial_nodes = make_bulk_nodes("drv_rb", "Stable", 300);
        db.replace_drive_tree(&drive, &initial_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);

        // 1. Force replace_drive_tree to fail AFTER DROP_GD_NODES_FTS5_TRIGGERS_SQL has run.
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch(
                "CREATE TRIGGER test_abort_bulk_replace BEFORE INSERT ON gd_nodes
                 WHEN new.id = 'boom_replace_node' BEGIN
                     SELECT RAISE(ABORT, 'injected replace_drive_tree failure');
                 END;",
            )
            .unwrap();
        }
        let mut failing_nodes = make_bulk_nodes("drv_rb", "Broken", 300);
        failing_nodes.push(sample_node(
            "boom_replace_node",
            "drv_rb",
            "drv_rb_dir",
            "BoomNode.mkv",
            false,
        ));
        let replace_err = db.replace_drive_tree(&drive, &failing_nodes);
        assert!(
            replace_err.is_err(),
            "replace_drive_tree must fail when injected trigger aborts"
        );
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch("DROP TRIGGER IF EXISTS test_abort_bulk_replace;")
                .unwrap();
        }
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_rb", "StableEpisode_0100", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .search_drive_nodes("drv_rb", "BrokenEpisode", "all", 10)
            .unwrap()
            .is_empty());

        // 2. Force delete_drive to fail AFTER DROP_GD_NODES_FTS5_TRIGGERS_SQL has run.
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch(
                "CREATE TRIGGER test_abort_bulk_delete BEFORE DELETE ON gd_drives
                 WHEN old.drive_id = 'drv_rb' BEGIN
                     SELECT RAISE(ABORT, 'injected delete_drive failure');
                 END;",
            )
            .unwrap();
        }
        let delete_err = db.delete_drive("drv_rb");
        assert!(
            delete_err.is_err(),
            "delete_drive must fail when injected trigger aborts"
        );
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch("DROP TRIGGER IF EXISTS test_abort_bulk_delete;")
                .unwrap();
        }
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_rb", "StableEpisode_0250", "all", 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_search_drive_nodes_parity_across_queries_and_filters() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("search_parity.db"))
            .unwrap()
            .blocking();
        assert!(
            db.inner.fts5_trigram_enabled,
            "bundled SQLite should support FTS5 trigram"
        );

        let drive = sample_drive("drv1", "MediaDrive");
        let other_drive = sample_drive("drv2", "OtherDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_drive(&other_drive).unwrap();

        let mut trashed_dir = sample_node("d_trashed", "drv1", "drv1", "TrashedSeason", true);
        trashed_dir.trashed = true;
        let mut trashed_file =
            sample_node("f_trashed", "drv1", "d_shows", "Episode_Trashed.mkv", false);
        trashed_file.trashed = true;

        let nodes = vec![
            sample_node("d_shows", "drv1", "drv1", "Shows", true),
            sample_node("d_ep_dir", "drv1", "d_shows", "Episode Specials", true),
            sample_node("d_slash", "drv1", "d_shows", "AC/DC Live", true),
            sample_node("d_cjk", "drv1", "drv1", "流浪地球合集", true),
            trashed_dir,
            // Under trashed ancestor (node itself is not trashed -> fallback /{name})
            sample_node(
                "f_under_trashed",
                "drv1",
                "d_trashed",
                "Episode_OrphanTrashed.mkv",
                false,
            ),
            // Under missing ancestor -> fallback /{name}
            sample_node(
                "f_missing_parent",
                "drv1",
                "nonexistent_dir",
                "Episode_MissingParent.mkv",
                false,
            ),
            // Cycle: cyc_a <-> cyc_b -> fallback /{name}
            sample_node("cyc_a", "drv1", "cyc_b", "CycleDirA", true),
            sample_node("cyc_b", "drv1", "cyc_a", "CycleDirB", true),
            sample_node("f_in_cycle", "drv1", "cyc_a", "Episode_Cycle.mkv", false),
            // Regular files covering all kinds, CJK, wildcards, special FTS5 chars, slash in name
            sample_node("f_ep1", "drv1", "d_ep_dir", "Episode 01 - Pilot.mkv", false),
            sample_node(
                "f_ep2",
                "drv1",
                "d_ep_dir",
                "episode 02 - sequel.MP4",
                false,
            ),
            sample_node("f_ep_sub", "drv1", "d_ep_dir", "Episode 01.zh.srt", false),
            sample_node(
                "f_ep_img",
                "drv1",
                "d_ep_dir",
                "Episode 01-thumb.jpg",
                false,
            ),
            sample_node("f_ep_nfo", "drv1", "d_ep_dir", "Episode 01.nfo", false),
            sample_node(
                "f_slash_file",
                "drv1",
                "d_slash",
                "Part 1/2 Episode.mkv",
                false,
            ),
            sample_node("f_cjk_vid", "drv1", "d_cjk", "流浪地球2.2023.mkv", false),
            sample_node(
                "f_cjk_sub",
                "drv1",
                "d_cjk",
                "流浪地球2.中文字幕.ass",
                false,
            ),
            sample_node(
                "f_wild_pct",
                "drv1",
                "d_shows",
                "100% Pure Episode.mkv",
                false,
            ),
            sample_node("f_wild_und", "drv1", "d_shows", "foo_bar_baz.mkv", false),
            sample_node(
                "f_wild_both",
                "drv1",
                "d_shows",
                "100%_test_file.txt",
                false,
            ),
            sample_node(
                "f_wild_bs",
                "drv1",
                "d_shows",
                r"path\with\slash.txt",
                false,
            ),
            sample_node(
                "f_quote",
                "drv1",
                "d_shows",
                "Director\"Cut\" (2024) [S01-E02].mkv",
                false,
            ),
            sample_node("f_star", "drv1", "d_shows", "Star*Wars Re:Zero.mp4", false),
            sample_node("f_short_a", "drv1", "d_shows", "A.mkv", false),
            sample_node("f_short_ab", "drv1", "d_shows", "AB.srt", false),
            trashed_file,
        ];
        db.replace_drive_tree(&drive, &nodes).unwrap();
        db.replace_drive_tree(
            &other_drive,
            &[sample_node(
                "other_ep",
                "drv2",
                "drv2",
                "Episode 99 Other.mkv",
                false,
            )],
        )
        .unwrap();

        let queries = [
            "e",             // 1-char ASCII
            "A",             // 1-char ASCII
            "Ep",            // 2-char ASCII
            "AB",            // 2-char ASCII
            "Episode",       // 3+ char ASCII
            "episode",       // case-insensitive ASCII
            "流",            // 1-char CJK (3 UTF-8 bytes!)
            "流浪",          // 2-char CJK (6 UTF-8 bytes!)
            "流浪地",        // 3-char CJK
            "中文字幕",      // 4-char CJK
            "%",             // 1-char wildcard
            "_",             // 1-char wildcard
            "100%",          // 3+ char with %
            "foo_bar",       // 3+ char with _
            "100%_test",     // 3+ char with % and _
            r"a\b",          // backslash non-match
            r"with\slash",   // 3+ char with literal backslash
            "Director\"Cut", // FTS5 double quote
            "S01-E02",       // FTS5 hyphen
            "(2024)",        // FTS5 parens
            "Star*Wars",     // FTS5 asterisk
            "Re:Zero",       // FTS5 colon
            "AC/DC",         // literal slash in folder name
            "Cycle",         // cycle fallback
            "MediaDrive",    // drive root name must be excluded (id != drive_id)
        ];
        let kinds = ["all", "", "dir", "video", "subtitle", "image", "meta"];
        let limits = [2usize, 5, 50];

        for &q in &queries {
            for &kind in &kinds {
                for &lim in &limits {
                    let expected = reference_baseline_search(&db, "drv1", q, kind, lim).unwrap();
                    let actual = db.search_drive_nodes("drv1", q, kind, lim).unwrap();
                    let exp_pairs: Vec<(&str, &str)> = expected
                        .iter()
                        .map(|(n, p)| (n.id.as_str(), p.as_str()))
                        .collect();
                    let act_pairs: Vec<(&str, &str)> = actual
                        .iter()
                        .map(|(n, p)| (n.id.as_str(), p.as_str()))
                        .collect();
                    assert_eq!(
                        act_pairs, exp_pairs,
                        "mismatch for query={:?}, kind={:?}, limit={}",
                        q, kind, lim
                    );
                }
            }
        }

        // Verify specific edge-case path expectations directly.
        let slash_res = db
            .search_drive_nodes("drv1", "Part 1/2", "all", 10)
            .unwrap();
        assert_eq!(slash_res.len(), 1);
        assert_eq!(
            slash_res[0].1,
            "/MediaDrive/Shows/AC\u{FF0F}DC Live/Part 1\u{FF0F}2 Episode.mkv"
        );

        let orphan_res = db
            .search_drive_nodes("drv1", "OrphanTrashed", "all", 10)
            .unwrap();
        assert_eq!(orphan_res.len(), 1);
        assert_eq!(orphan_res[0].1, "/Episode_OrphanTrashed.mkv");

        let cycle_res = db
            .search_drive_nodes("drv1", "Episode_Cycle", "all", 10)
            .unwrap();
        assert_eq!(cycle_res.len(), 1);
        assert_eq!(cycle_res[0].1, "/Episode_Cycle.mkv");

        // Verify truncation behavior (limit + 1 pattern used by filemanager::search_files).
        let trunc_check = db.search_drive_nodes("drv1", "Episode", "all", 4).unwrap();
        assert_eq!(trunc_check.len(), 4);
        assert_fts5_integrity(&db);
    }

    #[test]
    fn test_fts5_triggers_consistency_across_mutations_and_backfill() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("fts5_triggers.db");

        // 1. Simulate pre-existing DB without gd_nodes_fts to test one-time backfill on open.
        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(
                "CREATE TABLE gd_nodes (
                    id TEXT PRIMARY KEY,
                    drive_id TEXT NOT NULL,
                    parent_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    mime_type TEXT NOT NULL,
                    is_dir INTEGER NOT NULL,
                    size INTEGER NOT NULL DEFAULT 0,
                    md5_checksum TEXT NOT NULL DEFAULT '',
                    modified_time INTEGER NOT NULL DEFAULT 0,
                    shortcut_target_id TEXT NOT NULL DEFAULT '',
                    shortcut_target_mime TEXT NOT NULL DEFAULT '',
                    trashed INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO gd_nodes VALUES
                    ('drv1', 'drv1', '', 'LegacyDrive', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0),
                    ('legacy1', 'drv1', 'drv1', 'LegacyEpisode01.mkv', 'video/x-matroska', 0, 1024, '', 0, '', '', 0);",
            )
            .unwrap();
        }

        let db = Database::open(&db_path).unwrap().blocking();
        assert!(db.inner.fts5_trigram_enabled);
        let backfilled = db
            .search_drive_nodes("drv1", "LegacyEpisode", "all", 10)
            .unwrap();
        assert_eq!(backfilled.len(), 1);
        assert_eq!(backfilled[0].0.id, "legacy1");
        assert_fts5_integrity(&db);

        // Reopen DB to verify backfill is idempotent and doesn't corrupt FTS5.
        drop(db);
        let db = Database::open(&db_path).unwrap().blocking();
        let drive = sample_drive("drv1", "LegacyDrive");
        db.upsert_drive(&drive).unwrap();
        assert_fts5_integrity(&db);

        // 2. replace_drive_tree
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("dir_a", "drv1", "drv1", "SeasonOne", true),
                sample_node("f1", "drv1", "dir_a", "AlphaEpisode.mkv", false),
                sample_node("f2", "drv1", "dir_a", "BetaEpisode.mkv", false),
            ],
        )
        .unwrap();
        assert!(db
            .search_drive_nodes("drv1", "LegacyEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "AlphaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 3. upsert_node (insert new + replace existing with renamed title)
        db.upsert_node(&sample_node(
            "f3",
            "drv1",
            "dir_a",
            "GammaEpisode.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "GammaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        db.upsert_node(&sample_node(
            "f3",
            "drv1",
            "dir_a",
            "DeltaEpisode.mkv",
            false,
        ))
        .unwrap();
        assert!(db
            .search_drive_nodes("drv1", "GammaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "DeltaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 4. update_node_name
        db.update_node_name("f1", "RenamedAlpha.mkv").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "AlphaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "RenamedAlpha", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 5. delete_single_node
        db.delete_single_node("f2").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "BetaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);

        // 6. delete_node_subtree
        db.upsert_node(&sample_node("dir_sub", "drv1", "drv1", "SubFolder", true))
            .unwrap();
        db.upsert_node(&sample_node(
            "f_sub",
            "drv1",
            "dir_sub",
            "SubtreeEpisode.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "SubtreeEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        db.delete_node_subtree("dir_sub").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "SubtreeEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);

        // 7. commit_incremental_batch (upserts + subtree delete + single delete in one tx)
        db.upsert_node(&sample_node("dir_del", "drv1", "drv1", "DropMe", true))
            .unwrap();
        db.upsert_node(&sample_node(
            "f_del_sub",
            "drv1",
            "dir_del",
            "BatchDropSub.mkv",
            false,
        ))
        .unwrap();
        db.commit_incremental_batch(
            "drv1",
            &[
                sample_node(
                    "f_inc_new",
                    "drv1",
                    "dir_a",
                    "IncrementalEpisode.mkv",
                    false,
                ),
                sample_node("f3", "drv1", "dir_a", "EpsilonEpisode.mkv", false),
            ],
            &["dir_del".to_string()],
            &["f1".to_string()],
            Some("tok2"),
        )
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "IncrementalEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.search_drive_nodes("drv1", "EpsilonEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .search_drive_nodes("drv1", "DeltaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert!(db
            .search_drive_nodes("drv1", "RenamedAlpha", "all", 10)
            .unwrap()
            .is_empty());
        assert!(db
            .search_drive_nodes("drv1", "BatchDropSub", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);
    }

    #[test]
    fn test_batch_path_resolver_caches_shared_ancestors_under_single_lock() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("ancestor_cache.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv1", "MediaRoot");
        db.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("d_lib", "drv1", "drv1", "Library", true),
            sample_node("d_show", "drv1", "d_lib", "MyShow", true),
            sample_node("d_s1", "drv1", "d_show", "Season 1", true),
            sample_node("d_s2", "drv1", "d_show", "Season 2", true),
        ];
        for i in 0..20 {
            nodes.push(sample_node(
                &format!("s1_ep_{:02}", i),
                "drv1",
                "d_s1",
                &format!("Episode {:02}.mkv", i),
                false,
            ));
        }
        for i in 0..10 {
            nodes.push(sample_node(
                &format!("s2_ep_{:02}", i),
                "drv1",
                "d_s2",
                &format!("Episode {:02}.mkv", i + 20),
                false,
            ));
        }
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Verify each shared ancestor is queried at most once across 30 matched siblings.
        let matched: Vec<CloudNode> = nodes.iter().filter(|n| !n.is_dir).cloned().collect();
        let mut fetch_counts: HashMap<String, usize> = HashMap::new();
        {
            let conn = db.read_conn();
            let mut stmt = conn
                .prepare_cached(
                    "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
                )
                .unwrap();
            let mut cache: HashMap<String, Option<String>> = HashMap::new();
            type NodeAncestorRow = (String, String, String, String, bool);
            let mut fetch_node = |id: &str| -> Result<Option<NodeAncestorRow>> {
                *fetch_counts.entry(id.to_string()).or_insert(0) += 1;
                stmt.query_row(params![id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? != 0,
                    ))
                })
                .optional()
                .map_err(Into::into)
            };

            let mut resolved = Vec::new();
            for n in &matched {
                resolved.push(
                    BlockingReadDb::resolve_matched_node_path_cached(
                        n,
                        &mut cache,
                        &mut fetch_node,
                    )
                    .unwrap(),
                );
            }
            assert_eq!(resolved.len(), 30);
            assert_eq!(
                resolved[0],
                "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
            );
            assert_eq!(
                resolved[20],
                "/MediaRoot/Library/MyShow/Season 2/Episode 20.mkv"
            );
        }

        // Every shared ancestor directory must be fetched at most once.
        for ancestor_id in ["d_s1", "d_s2", "d_show", "d_lib", "drv1"] {
            assert_eq!(
                fetch_counts.get(ancestor_id).copied().unwrap_or(0),
                1,
                "ancestor {} should be fetched exactly once",
                ancestor_id
            );
        }
        // Matched leaf files themselves must not be re-fetched from SQLite at all.
        assert_eq!(fetch_counts.len(), 5);

        // Verify search_drive_nodes holds at most ONE reader connection from the pool:
        // hold READER_POOL_SIZE - 1 connections so only 1 remains; nested acquire would deadlock.
        let _held_readers: Vec<_> = (0..(READER_POOL_SIZE - 1))
            .map(|_| db.read_conn())
            .collect();
        let results = db.search_drive_nodes("drv1", "Episode", "all", 50).unwrap();
        assert_eq!(results.len(), 30);
        assert_eq!(
            results[0].1,
            "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
        );
    }

    #[test]
    fn test_search_drive_nodes_50k_benchmark() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench_50k.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("bench_drive", "BenchDrive");
        db.upsert_drive(&drive).unwrap();

        // Build a 50,000-node tree: 50 shows x 5 seasons = 250 season folders, ~199 files per season.
        let mut nodes = Vec::with_capacity(50_000);
        let mut idx = 0usize;
        for s in 0..50 {
            let show_id = format!("show_{:03}", s);
            nodes.push(sample_node(
                &show_id,
                "bench_drive",
                "bench_drive",
                &format!("Series {:03}", s),
                true,
            ));
            idx += 1;
            for sea in 0..5 {
                let sea_id = format!("show_{:03}_s{:02}", s, sea);
                nodes.push(sample_node(
                    &sea_id,
                    "bench_drive",
                    &show_id,
                    &format!("Season {:02}", sea + 1),
                    true,
                ));
                idx += 1;
                for f in 0..199 {
                    if idx >= 50_000 {
                        break;
                    }
                    // ~1% (~500 files) match "Episode", rest are non-matching media/meta files.
                    let name = if f % 100 == 0 || (s < 10 && f == 50) {
                        format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f)
                    } else {
                        format!("Clip_{:03}_{:02}_{:03}.mkv", s, sea + 1, f)
                    };
                    nodes.push(sample_node(
                        &format!("f_{:05}", idx),
                        "bench_drive",
                        &sea_id,
                        &name,
                        false,
                    ));
                    idx += 1;
                }
            }
        }
        assert!(nodes.len() >= 49_500);
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Warmup + parity check
        let baseline_res =
            reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
        let optimized_res = db
            .search_drive_nodes("bench_drive", "Episode", "all", 201)
            .unwrap();
        assert_eq!(optimized_res.len(), 201);
        let base_pairs: Vec<(&str, &str)> = baseline_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let opt_pairs: Vec<(&str, &str)> = optimized_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(opt_pairs, base_pairs);

        let rounds = 11usize;
        let mut baseline_us = Vec::with_capacity(rounds);
        let mut optimized_us = Vec::with_capacity(rounds);
        for _ in 0..rounds {
            let t0 = std::time::Instant::now();
            let r = reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
            assert_eq!(r.len(), 201);
            baseline_us.push(t0.elapsed().as_micros());

            let t1 = std::time::Instant::now();
            let r2 = db
                .search_drive_nodes("bench_drive", "Episode", "all", 201)
                .unwrap();
            assert_eq!(r2.len(), 201);
            optimized_us.push(t1.elapsed().as_micros());
        }
        baseline_us.sort_unstable();
        optimized_us.sort_unstable();
        let base_med_ms = baseline_us[rounds / 2] as f64 / 1000.0;
        let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
        eprintln!(
            "[50k search bench] baseline LIKE+uncached median = {:.2} ms | FTS5+cached median = {:.2} ms ({:.1}x faster)",
            base_med_ms,
            opt_med_ms,
            base_med_ms / opt_med_ms.max(0.001)
        );
        assert!(
            optimized_us[rounds / 2] < baseline_us[rounds / 2],
            "FTS5 + cached batch path resolution ({:.2} ms) should beat baseline ({:.2} ms)",
            opt_med_ms,
            base_med_ms
        );
    }

    #[test]
    fn test_search_drive_nodes_50k_broad_match_parity_and_latency() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench_50k_broad.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("bench_broad_drive", "BenchBroadDrive");
        db.upsert_drive(&drive).unwrap();

        // Build a 50,000+ node tree where ~50,000 files match "Episode" (broad match).
        let mut nodes = Vec::with_capacity(50_300);
        let mut idx = 0usize;
        for s in 0..50 {
            let show_id = format!("show_{:03}", s);
            nodes.push(sample_node(
                &show_id,
                "bench_broad_drive",
                "bench_broad_drive",
                &format!("Series {:03}", s),
                true,
            ));
            for sea in 0..5 {
                let sea_id = format!("show_{:03}_s{:02}", s, sea);
                nodes.push(sample_node(
                    &sea_id,
                    "bench_broad_drive",
                    &show_id,
                    &format!("Season {:02}", sea + 1),
                    true,
                ));
                for f in 0..200 {
                    let name = format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f);
                    nodes.push(sample_node(
                        &format!("f_{:05}", idx),
                        "bench_broad_drive",
                        &sea_id,
                        &name,
                        false,
                    ));
                    idx += 1;
                }
            }
        }
        assert!(nodes.len() >= 50_000);
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Also add a second small drive to verify multi-drive selectivity fallback parity.
        let small_drive = sample_drive("small_drive", "SmallDrive");
        db.upsert_drive(&small_drive).unwrap();
        db.replace_drive_tree(
            &small_drive,
            &[
                sample_node("sd_dir", "small_drive", "small_drive", "Episodes", true),
                sample_node(
                    "sd_f1",
                    "small_drive",
                    "sd_dir",
                    "Pilot.Episode.01.mkv",
                    false,
                ),
                sample_node("sd_f2", "small_drive", "sd_dir", "Bonus.mkv", false),
            ],
        )
        .unwrap();

        // Warmup + exact parity check against reference_baseline_search on broad drive.
        for kind in ["all", "video", "dir"] {
            let baseline_res =
                reference_baseline_search(&db, "bench_broad_drive", "Episode", kind, 201).unwrap();
            let optimized_res = db
                .search_drive_nodes("bench_broad_drive", "Episode", kind, 201)
                .unwrap();
            let base_pairs: Vec<(&str, &str)> = baseline_res
                .iter()
                .map(|(n, p)| (n.id.as_str(), p.as_str()))
                .collect();
            let opt_pairs: Vec<(&str, &str)> = optimized_res
                .iter()
                .map(|(n, p)| (n.id.as_str(), p.as_str()))
                .collect();
            assert_eq!(
                opt_pairs, base_pairs,
                "broad-match parity mismatch for kind={}",
                kind
            );
        }

        // Verify parity on the second small drive even when global FTS5 matches exceed threshold.
        let small_base =
            reference_baseline_search(&db, "small_drive", "Episode", "all", 50).unwrap();
        let small_opt = db
            .search_drive_nodes("small_drive", "Episode", "all", 50)
            .unwrap();
        let small_base_pairs: Vec<(&str, &str)> = small_base
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let small_opt_pairs: Vec<(&str, &str)> = small_opt
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(small_opt_pairs, small_base_pairs);
        assert_eq!(small_opt.len(), 2);

        let rounds = 11usize;
        let mut optimized_us = Vec::with_capacity(rounds);
        for _ in 0..rounds {
            let t0 = std::time::Instant::now();
            let r = db
                .search_drive_nodes("bench_broad_drive", "Episode", "all", 201)
                .unwrap();
            assert_eq!(r.len(), 201);
            optimized_us.push(t0.elapsed().as_micros());
        }
        optimized_us.sort_unstable();
        let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
        eprintln!(
            "[50k broad search bench] selectivity-gated median = {:.2} ms",
            opt_med_ms
        );
        assert!(
            opt_med_ms < 20.0,
            "broad 50k search median ({:.2} ms) should stay below 20 ms target",
            opt_med_ms
        );
    }

    #[test]
    fn test_update_drive_watch_channel_preserves_sync_cursors_and_metadata() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("partial_watch.db"))
            .unwrap()
            .blocking();

        let full_ts = DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let inc_ts = DateTime::parse_from_rfc3339("2026-06-01T10:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let cal_ts = DateTime::parse_from_rfc3339("2026-06-01T09:30:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mut drive = sample_drive("drv_watch", "WatchDrive");
        drive.start_page_token = "tok_old".to_string();
        drive.watch_channel_id = "ch_old".to_string();
        drive.watch_resource_id = "res_old".to_string();
        drive.watch_expiration = Some(1_700_000_000_000);
        drive.total_nodes = 10;
        db.upsert_drive(&drive).unwrap();

        // Simulate a concurrent sync advancing start_page_token, total_nodes, timestamps, and concurrency fields.
        let mut synced_drive = drive.clone();
        synced_drive.start_page_token = "tok_newer_999".to_string();
        synced_drive.total_nodes = 42_500;
        synced_drive.last_full_sync_at = Some(full_ts);
        synced_drive.last_inc_sync_at = Some(inc_ts);
        synced_drive.pull_concurrency_mode = "manual".to_string();
        synced_drive.pull_concurrency = 16;
        synced_drive.pull_stream_cap = 32;
        synced_drive.pull_calibrated_at = Some(cal_ts);
        db.upsert_drive(&synced_drive).unwrap();

        // Partial watch renewal update must only touch the 3 watch columns.
        db.update_drive_watch_channel("drv_watch", "ch_new", "res_new", Some(1_800_000_000_000))
            .unwrap();

        let after_renew = db.get_drive("drv_watch").unwrap().unwrap();
        assert_eq!(after_renew.watch_channel_id, "ch_new");
        assert_eq!(after_renew.watch_resource_id, "res_new");
        assert_eq!(after_renew.watch_expiration, Some(1_800_000_000_000));
        assert_eq!(after_renew.start_page_token, "tok_newer_999");
        assert_eq!(after_renew.total_nodes, 42_500);
        assert_eq!(after_renew.last_full_sync_at, Some(full_ts));
        assert_eq!(after_renew.last_inc_sync_at, Some(inc_ts));
        assert_eq!(after_renew.pull_concurrency_mode, "manual");
        assert_eq!(after_renew.pull_concurrency, 16);
        assert_eq!(after_renew.pull_stream_cap, 32);
        assert_eq!(after_renew.pull_calibrated_at, Some(cal_ts));

        // Clearing watch columns via partial update must also preserve sync state.
        db.update_drive_watch_channel("drv_watch", "", "", None)
            .unwrap();

        let after_stop = db.get_drive("drv_watch").unwrap().unwrap();
        assert!(after_stop.watch_channel_id.is_empty());
        assert!(after_stop.watch_resource_id.is_empty());
        assert_eq!(after_stop.watch_expiration, None);
        assert_eq!(after_stop.start_page_token, "tok_newer_999");
        assert_eq!(after_stop.total_nodes, 42_500);
        assert_eq!(after_stop.last_full_sync_at, Some(full_ts));
        assert_eq!(after_stop.last_inc_sync_at, Some(inc_ts));
    }

    #[test]
    fn test_get_drive_uses_primary_key_index_and_skips_list_drives() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("pk_drive.db")).unwrap();
        let db = db_handle.blocking();

        for i in 0..5 {
            db.upsert_drive(&sample_drive(
                &format!("drv_{}", i),
                &format!("Drive {}", i),
            ))
            .unwrap();
        }

        db_handle.reset_query_stats();
        let found = db.get_drive("drv_3").unwrap().expect("drv_3 must exist");
        assert_eq!(found.drive_id, "drv_3");
        assert_eq!(found.drive_name, "Drive 3");
        assert!(db.get_drive("drv_missing").unwrap().is_none());

        let qstats = db_handle.query_stats();
        assert_eq!(qstats.get_drive_calls, 2);
        assert_eq!(
            qstats.list_drives_calls, 0,
            "get_drive must not fall back to full-table list_drives()"
        );

        // Verify SQLite query planner uses primary-key SEARCH instead of full-table SCAN.
        let conn = db.read_conn();
        let plan: String = conn
            .query_row(
                &format!(
                    "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE drive_id = ?1",
                    DRIVE_SELECT_COLS
                ),
                params!["drv_3"],
                |r| r.get::<_, String>(3),
            )
            .unwrap();
        assert!(
            plan.to_uppercase().contains("SEARCH"),
            "Expected indexed SEARCH plan for get_drive, got: {}",
            plan
        );
    }

    #[test]
    fn test_get_accounts_by_ids_batches_in_single_query() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("batch_accts.db")).unwrap();
        let db = db_handle.blocking();

        for i in 0..25 {
            let acc = GoogleAccount {
                id: format!("acc_{:02}", i),
                name: format!("Acc {}", i),
                email: format!("acc{}@example.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: format!("proj_{}", i % 3),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: i % 5 != 0,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            db.upsert_account(&acc).unwrap();
        }

        db_handle.reset_query_stats();
        assert!(db.get_accounts_by_ids(&[]).unwrap().is_empty());
        assert_eq!(db_handle.query_stats().get_accounts_by_ids_calls, 0);

        let mut req_ids: Vec<String> = (0..20).map(|i| format!("acc_{:02}", i)).collect();
        req_ids.push("acc_03".to_string()); // duplicate
        req_ids.push("acc_missing".to_string()); // non-existent

        let loaded = db.get_accounts_by_ids(&req_ids).unwrap();
        assert_eq!(loaded.len(), 20);
        assert!(loaded.contains_key("acc_00"));
        assert!(loaded.contains_key("acc_19"));
        assert!(!loaded.contains_key("acc_missing"));

        let qstats = db_handle.query_stats();
        assert_eq!(
            qstats.get_accounts_by_ids_calls, 1,
            "Batch account lookup must execute in a single SQLite query"
        );
        assert_eq!(qstats.get_account_calls, 0);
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
    fn test_replace_folder_direct_children_concurrent_atomicity() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("replace_children_conc.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_rep", "ReplaceDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[sample_node("dir_p", "drv_rep", "drv_rep", "Folder", true)],
        )
        .unwrap();

        let worker_count = 6usize;
        let sets: Vec<Vec<CloudNode>> = (0..worker_count)
            .map(|w| {
                (0..8usize)
                    .map(|j| {
                        sample_node(
                            &format!("set{}_child{}", w, j),
                            "drv_rep",
                            "dir_p",
                            &format!("S{}_File{}.mkv", w, j),
                            false,
                        )
                    })
                    .collect()
            })
            .collect();

        let valid_id_sets: Vec<HashSet<String>> = sets
            .iter()
            .map(|s| s.iter().map(|n| n.id.clone()).collect())
            .collect();

        for _round in 0..8 {
            let barrier = Arc::new(std::sync::Barrier::new(worker_count));
            let mut handles = Vec::with_capacity(worker_count);
            for set in sets.iter().take(worker_count) {
                let db_w = db.clone();
                let bar = barrier.clone();
                let children = set.clone();
                handles.push(std::thread::spawn(move || {
                    bar.wait();
                    db_w.replace_folder_direct_children("drv_rep", "dir_p", &children)
                        .unwrap();
                }));
            }
            for h in handles {
                h.join().unwrap();
            }

            let actual: HashSet<String> = db
                .browse_children("drv_rep", "dir_p")
                .unwrap()
                .into_iter()
                .map(|n| n.id)
                .collect();
            assert!(
                valid_id_sets.iter().any(|expected| expected == &actual),
                "concurrent replace_folder_direct_children must leave one complete child set without stale or missing rows; got {:?}",
                actual
            );
        }
    }

    #[test]
    fn test_set_kv_rejects_invalid_config_without_mutating_db_or_cache() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("set_kv_validate.db"))
            .unwrap()
            .blocking();

        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_level = "debug".to_string();
        db.save_config(&cfg).unwrap();

        let before_raw = db.get_kv("config").unwrap().unwrap();
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");

        // Invalid config JSON must error and leave both app_kv and config_cache unchanged.
        let err = db.set_kv("config", "{not valid app config json");
        assert!(err.is_err(), "set_kv must reject invalid AppConfig JSON");
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(before_raw.as_str())
        );

        // Valid config JSON must update both app_kv and config_cache atomically.
        cfg.logging.log_level = "quiet".to_string();
        let valid_json = serde_json::to_string(&cfg).unwrap();
        db.set_kv("config", &valid_json).unwrap();
        assert_eq!(db.load_config().unwrap().logging.log_level, "quiet");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(valid_json.as_str())
        );
    }

    #[test]
    fn test_transactional_writes_save_pending_approval_delete_account_delete_pool() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("tx_writes.db"))
            .unwrap()
            .blocking();

        // 1. save_pending_approval deduplicates and commits atomically under concurrency.
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for i in 0..4 {
            let db_c = db.clone();
            let bar = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let batch = PendingApprovalBatch {
                    id: format!("batch_{}", i),
                    task_id: "task_tx".into(),
                    task_name: "TxTask".into(),
                    created_at: Utc::now(),
                    reason: "tx test".into(),
                    delete_strm_paths: vec!["/a/b.strm".into(), "/a/a.strm".into()],
                    delete_folder_paths: vec![],
                };
                bar.wait();
                db_c.save_pending_approval(&batch).unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let pending = db.list_pending_approvals().unwrap();
        assert_eq!(
            pending.len(),
            1,
            "deduplicated save_pending_approval must leave exactly 1 batch"
        );

        // 2. delete_account atomically removes account, drive roles, watch_account_id, and pool membership.
        let acc = GoogleAccount {
            id: "acc_tx_1".into(),
            name: "Acc1".into(),
            email: "sa@example.com".into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).unwrap();
        db.upsert_account_drive_role(&AccountDriveRole {
            account_id: "acc_tx_1".into(),
            drive_id: "drv_tx".into(),
            role: "organizer".into(),
            can_read: true,
            can_upload: true,
            can_trash_move: true,
            error: String::new(),
            checked_at: Utc::now(),
        })
        .unwrap();
        let pool = AccountPool {
            id: "pool_tx_1".into(),
            name: "Pool1".into(),
            description: String::new(),
            account_ids: vec!["acc_tx_1".into(), "acc_other".into()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 60,
            created_at: Utc::now(),
        };
        db.upsert_pool(&pool).unwrap();
        let mut drv = sample_drive("drv_tx", "TxDrive");
        drv.watch_account_id = "acc_tx_1".into();
        drv.pool_id = "pool_tx_1".into();
        db.upsert_drive(&drv).unwrap();

        db.delete_account("acc_tx_1").unwrap();
        assert!(db.get_account("acc_tx_1").unwrap().is_none());
        assert!(db.list_account_drive_roles().unwrap().is_empty());
        assert_eq!(
            db.get_drive("drv_tx").unwrap().unwrap().watch_account_id,
            ""
        );
        assert_eq!(
            db.get_pool("pool_tx_1").unwrap().unwrap().account_ids,
            vec!["acc_other".to_string()]
        );

        // 3. delete_pool atomically removes pool and clears drive pool_id.
        db.delete_pool("pool_tx_1").unwrap();
        assert!(db.get_pool("pool_tx_1").unwrap().is_none());
        assert_eq!(db.get_drive("drv_tx").unwrap().unwrap().pool_id, "");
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

    #[test]
    fn test_inspect_duplicate_siblings_summary_accuracy_all_categories() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_accuracy.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_dup", "MediaDrive");
        db.upsert_drive(&drive).unwrap();

        let other_drive = sample_drive("drv_other", "OtherDrive");
        db.upsert_drive(&other_drive).unwrap();

        let mut nodes: Vec<CloudNode> = Vec::new();

        // Top-level directories under root
        nodes.push(sample_node(
            "dir_movies",
            "drv_dup",
            "drv_dup",
            "Movies",
            true,
        ));
        nodes.push(sample_node(
            "dir_empty_parent",
            "drv_dup",
            "drv_dup",
            "EmptyParent",
            true,
        ));
        nodes.push(sample_node(
            "dir_empty_child",
            "drv_dup",
            "dir_empty_parent",
            "EmptyChild",
            true,
        ));

        // 1. Duplicate directories under /MediaDrive/Movies:
        //    dup_dir_b has 2 direct children, dup_dir_a has 1 direct child, dup_dir_c has 1 direct child + newer mtime
        let mut dup_dir_a = sample_node("dup_dir_a", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_a.modified_time = 100;
        let mut dup_dir_b = sample_node("dup_dir_b", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_b.modified_time = 50;
        let mut dup_dir_c = sample_node("dup_dir_c", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_c.modified_time = 200;
        nodes.push(dup_dir_a);
        nodes.push(dup_dir_b);
        nodes.push(dup_dir_c);

        // Children of duplicate directories (making all 3 non-empty, plus testing direct_child_count)
        nodes.push(sample_node(
            "f_b1",
            "drv_dup",
            "dup_dir_b",
            "ep1.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_b2",
            "drv_dup",
            "dup_dir_b",
            "ep2.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_a1",
            "drv_dup",
            "dup_dir_a",
            "ep1.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_c1",
            "drv_dup",
            "dup_dir_c",
            "ep1.mkv",
            false,
        ));
        // Trashed child of dup_dir_a must NOT count toward direct_child_count
        let mut trashed_child =
            sample_node("f_a_trashed", "drv_dup", "dup_dir_a", "old.mkv", false);
        trashed_child.trashed = true;
        nodes.push(trashed_child);

        // 2. Identical duplicate files (same size, matching MD5 / one empty MD5)
        let mut id_f1 = sample_node("id_f1", "drv_dup", "dir_movies", "Same.mkv", false);
        id_f1.size = 5000;
        id_f1.md5_checksum = "abc123".to_string();
        id_f1.modified_time = 300;
        let mut id_f2 = sample_node("id_f2", "drv_dup", "dir_movies", "Same.mkv", false);
        id_f2.size = 5000;
        id_f2.md5_checksum = String::new();
        id_f2.modified_time = 400;
        nodes.push(id_f1);
        nodes.push(id_f2);

        // 3. Size mismatch duplicate files
        let mut mm_f1 = sample_node("mm_f1", "drv_dup", "dir_movies", "DiffSize.mkv", false);
        mm_f1.size = 2000;
        mm_f1.modified_time = 100;
        let mut mm_f2 = sample_node("mm_f2", "drv_dup", "dir_movies", "DiffSize.mkv", false);
        mm_f2.size = 8000;
        mm_f2.modified_time = 50;
        nodes.push(mm_f1);
        nodes.push(mm_f2);

        // 4. Same size, different MD5 -> also file_size_mismatch
        let mut md5_f1 = sample_node("md5_f1", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
        md5_f1.size = 4096;
        md5_f1.md5_checksum = "aaa".to_string();
        md5_f1.modified_time = 200;
        let mut md5_f2 = sample_node("md5_f2", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
        md5_f2.size = 4096;
        md5_f2.md5_checksum = "bbb".to_string();
        md5_f2.modified_time = 200;
        nodes.push(md5_f1);
        nodes.push(md5_f2);

        // 5. Duplicate file group with a truly zero-byte file -> file_has_zero_byte
        let mut zb_f1 = sample_node("zb_f1", "drv_dup", "dir_movies", "Broken.mkv", false);
        zb_f1.size = 0;
        let mut zb_f2 = sample_node("zb_f2", "drv_dup", "dir_movies", "Broken.mkv", false);
        zb_f2.size = 1024;
        nodes.push(zb_f1);
        nodes.push(zb_f2);

        // 6. Standalone truly zero-byte file (counted in standalone_zero_byte_files along with zb_f1)
        let mut zb_solo = sample_node("zb_solo", "drv_dup", "dir_movies", "Empty.bin", false);
        zb_solo.size = 0;
        nodes.push(zb_solo);

        // 7. Google Docs (size=0, mime application/vnd.google-apps.document) -> NOT zero-byte!
        let mut gdoc1 = sample_node("gdoc_1", "drv_dup", "dir_movies", "Notes", false);
        gdoc1.size = 0;
        gdoc1.mime_type = "application/vnd.google-apps.document".to_string();
        let mut gdoc2 = sample_node("gdoc_2", "drv_dup", "dir_movies", "Notes", false);
        gdoc2.size = 0;
        gdoc2.mime_type = "application/vnd.google-apps.document".to_string();
        nodes.push(gdoc1);
        nodes.push(gdoc2);

        // 8. Shortcut (size=0, shortcut_target_id != "") -> NOT zero-byte!
        let mut sc = sample_node("sc_1", "drv_dup", "dir_movies", "Link", false);
        sc.size = 0;
        sc.mime_type = "application/octet-stream".to_string();
        sc.shortcut_target_id = "f_a1".to_string();
        nodes.push(sc);

        // 9. Trashed zero-byte file and trashed duplicate must be ignored
        let mut zb_trashed = sample_node("zb_trashed", "drv_dup", "dir_movies", "Dead.bin", false);
        zb_trashed.size = 0;
        zb_trashed.trashed = true;
        nodes.push(zb_trashed);

        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Insert duplicate nodes in another drive to verify drive isolation
        db.replace_drive_tree(
            &other_drive,
            &[
                sample_node("o_f1", "drv_other", "drv_other", "Dup.mkv", false),
                sample_node("o_f2", "drv_other", "drv_other", "Dup.mkv", false),
            ],
        )
        .unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_dup", true)
            .unwrap();
        assert!(summary.account_read_only);
        assert_eq!(summary.total_duplicate_groups, 6);
        assert_eq!(summary.duplicate_dir_groups, 1);
        assert_eq!(summary.duplicate_file_mismatch_groups, 2); // DiffSize.mkv, DiffMd5.mkv
        assert_eq!(summary.duplicate_file_zero_groups, 1); // Broken.mkv
        assert_eq!(summary.duplicate_file_identical_groups, 2); // Notes (gdoc), Same.mkv
        assert_eq!(summary.standalone_zero_byte_files, 2); // zb_f1 + zb_solo (excludes gdoc, shortcut, trashed)
        assert_eq!(summary.empty_dirs, 2); // dir_empty_parent + dir_empty_child

        // Verify exact group ordering: dir_duplicate -> file_size_mismatch -> file_has_zero_byte -> file_identical
        let kinds_and_names: Vec<(&str, &str, &str)> = summary
            .groups
            .iter()
            .map(|g| {
                (
                    g.conflict_kind.as_str(),
                    g.parent_path.as_str(),
                    g.name.as_str(),
                )
            })
            .collect();
        assert_eq!(
            kinds_and_names,
            vec![
                ("dir_duplicate", "/MediaDrive/Movies", "Season 1"),
                ("file_size_mismatch", "/MediaDrive/Movies", "DiffMd5.mkv"),
                ("file_size_mismatch", "/MediaDrive/Movies", "DiffSize.mkv"),
                ("file_has_zero_byte", "/MediaDrive/Movies", "Broken.mkv"),
                ("file_identical", "/MediaDrive/Movies", "Notes"),
                ("file_identical", "/MediaDrive/Movies", "Same.mkv"),
            ]
        );

        // Verify duplicate dir member sorting: direct_child_count DESC, modified_time DESC, id ASC
        let dir_grp = &summary.groups[0];
        assert_eq!(
            dir_grp.node_ids,
            vec!["dup_dir_b", "dup_dir_c", "dup_dir_a"]
        );
        assert_eq!(dir_grp.nodes[0].child_count, 2);
        assert_eq!(dir_grp.nodes[1].child_count, 1);
        assert_eq!(dir_grp.nodes[2].child_count, 1);

        // Verify file member sorting: size DESC, modified_time DESC, id ASC
        let diff_size_grp = &summary.groups[2];
        assert_eq!(diff_size_grp.node_ids, vec!["mm_f2", "mm_f1"]);
        let same_grp = &summary.groups[5];
        assert_eq!(same_grp.node_ids, vec!["id_f2", "id_f1"]);
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_cycles_and_unresolved_ancestors() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_cycles.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_cyc", "CycleDrive");
        db.upsert_drive(&drive).unwrap();

        let mut trashed_anc = sample_node("trashed_anc", "drv_cyc", "drv_cyc", "TrashedAnc", true);
        trashed_anc.trashed = true;

        let nodes = vec![
            // Empty 2-node cycle: cyc_a <-> cyc_b (2 empty dirs)
            sample_node("cyc_a", "drv_cyc", "cyc_b", "CycA", true),
            sample_node("cyc_b", "drv_cyc", "cyc_a", "CycB", true),
            // Duplicate dirs inside cyc_a (also empty -> +2 empty dirs)
            sample_node("cyc_dup_1", "drv_cyc", "cyc_a", "DupInCyc", true),
            sample_node("cyc_dup_2", "drv_cyc", "cyc_a", "DupInCyc", true),
            // Non-empty 2-node cycle: cyc_c <-> cyc_d with a file in cyc_d (0 empty dirs)
            sample_node("cyc_c", "drv_cyc", "cyc_d", "CycC", true),
            sample_node("cyc_d", "drv_cyc", "cyc_c", "CycD", true),
            sample_node("cyc_file", "drv_cyc", "cyc_d", "movie.mkv", false),
            // Self-loop directory without files (1 empty dir)
            sample_node("self_empty", "drv_cyc", "self_empty", "SelfEmpty", true),
            // Self-loop directory with a file (0 empty dirs)
            sample_node("self_full", "drv_cyc", "self_full", "SelfFull", true),
            sample_node("self_file", "drv_cyc", "self_full", "video.mkv", false),
            // Missing parent_id ("ghost_parent") with duplicate files
            sample_node("ghost_f1", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
            sample_node("ghost_f2", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
            // Trashed ancestor -> active child dir with duplicate files
            trashed_anc,
            sample_node(
                "under_trashed",
                "drv_cyc",
                "trashed_anc",
                "UnderTrashed",
                true,
            ),
            sample_node("ut_f1", "drv_cyc", "under_trashed", "Clip.mkv", false),
            sample_node("ut_f2", "drv_cyc", "under_trashed", "Clip.mkv", false),
        ];

        db.replace_drive_tree(&drive, &nodes).unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_cyc", false)
            .unwrap();
        assert!(!summary.account_read_only);
        // Empty dirs: cyc_a, cyc_b, cyc_dup_1, cyc_dup_2, self_empty = 5
        assert_eq!(summary.empty_dirs, 5);
        assert_eq!(summary.total_duplicate_groups, 3);

        let paths: HashMap<(String, String), String> = summary
            .groups
            .iter()
            .map(|g| ((g.parent_id.clone(), g.name.clone()), g.parent_path.clone()))
            .collect();
        assert_eq!(
            paths
                .get(&("cyc_a".to_string(), "DupInCyc".to_string()))
                .map(String::as_str),
            Some("/_unresolved/cyc_a")
        );
        assert_eq!(
            paths
                .get(&("ghost_parent".to_string(), "Orphan.mkv".to_string()))
                .map(String::as_str),
            Some("/_unresolved/ghost_parent")
        );
        assert_eq!(
            paths
                .get(&("under_trashed".to_string(), "Clip.mkv".to_string()))
                .map(String::as_str),
            Some("/_unresolved/under_trashed")
        );
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_ordering_and_500_truncation() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_500.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_500", "BigDrive");
        db.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("dir_a", "drv_500", "drv_500", "Alpha", true),
            sample_node("dir_b", "drv_500", "drv_500", "Beta", true),
        ];

        // 10 dir_duplicate groups (prio 0)
        for i in 0..10usize {
            let name = format!("DupDir_{:03}", i);
            nodes.push(sample_node(
                &format!("dd_{}_1", i),
                "drv_500",
                "dir_a",
                &name,
                true,
            ));
            nodes.push(sample_node(
                &format!("dd_{}_2", i),
                "drv_500",
                "dir_a",
                &name,
                true,
            ));
        }
        // 15 file_size_mismatch groups (prio 1)
        for i in 0..15usize {
            let name = format!("Mismatch_{:03}.mkv", i);
            let mut f1 = sample_node(&format!("mm_{}_1", i), "drv_500", "dir_a", &name, false);
            f1.size = 100;
            let mut f2 = sample_node(&format!("mm_{}_2", i), "drv_500", "dir_a", &name, false);
            f2.size = 200;
            nodes.push(f1);
            nodes.push(f2);
        }
        // 20 file_has_zero_byte groups (prio 2)
        for i in 0..20usize {
            let name = format!("Zero_{:03}.mkv", i);
            let mut f1 = sample_node(&format!("zb_{}_1", i), "drv_500", "dir_a", &name, false);
            f1.size = 0;
            let f2 = sample_node(&format!("zb_{}_2", i), "drv_500", "dir_a", &name, false);
            nodes.push(f1);
            nodes.push(f2);
        }
        // 515 file_identical groups (prio 3): 5 with count=3, 510 with count=2 split across Alpha and Beta
        for i in 0..5usize {
            let name = format!("Ident3_{:03}.mkv", i);
            for k in 0..3usize {
                nodes.push(sample_node(
                    &format!("id3_{}_{}", i, k),
                    "drv_500",
                    "dir_b",
                    &name,
                    false,
                ));
            }
        }
        for i in 0..510usize {
            let parent = if i % 2 == 0 { "dir_a" } else { "dir_b" };
            let name = format!("Ident2_{:03}.mkv", i);
            nodes.push(sample_node(
                &format!("id2_{}_1", i),
                "drv_500",
                parent,
                &name,
                false,
            ));
            nodes.push(sample_node(
                &format!("id2_{}_2", i),
                "drv_500",
                parent,
                &name,
                false,
            ));
        }

        db.replace_drive_tree(&drive, &nodes).unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_500", false)
            .unwrap();
        assert_eq!(summary.total_duplicate_groups, 560);
        assert_eq!(summary.duplicate_dir_groups, 10);
        assert_eq!(summary.duplicate_file_mismatch_groups, 15);
        assert_eq!(summary.duplicate_file_zero_groups, 20);
        assert_eq!(summary.duplicate_file_identical_groups, 515);
        assert_eq!(summary.groups.len(), 500);

        // First 10 must be dir_duplicate
        assert!(summary.groups[..10]
            .iter()
            .all(|g| g.conflict_kind == "dir_duplicate"));
        // Next 15 must be file_size_mismatch
        assert!(summary.groups[10..25]
            .iter()
            .all(|g| g.conflict_kind == "file_size_mismatch"));
        // Next 20 must be file_has_zero_byte
        assert!(summary.groups[25..45]
            .iter()
            .all(|g| g.conflict_kind == "file_has_zero_byte"));
        // Next 5 must be the count=3 file_identical groups
        assert!(summary.groups[45..50]
            .iter()
            .all(|g| g.conflict_kind == "file_identical" && g.count == 3));
        // Remaining 450 must be count=2 file_identical groups sorted by (parent_path ASC, name ASC):
        // All 255 Alpha groups first, then the first 195 Beta groups!
        assert!(summary.groups[50..305]
            .iter()
            .all(|g| g.parent_path == "/BigDrive/Alpha" && g.count == 2));
        assert!(summary.groups[305..500]
            .iter()
            .all(|g| g.parent_path == "/BigDrive/Beta" && g.count == 2));
        assert_eq!(summary.groups[305].name, "Ident2_001.mkv");
        assert_eq!(summary.groups[499].name, "Ident2_389.mkv");
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_query_plans_use_covering_indexes() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("dup_eqp.db");
        let db = Database::open(&db_path).unwrap();
        // Verify idempotent re-open with CREATE INDEX IF NOT EXISTS
        drop(db);
        let db = Database::open(&db_path).unwrap().blocking();

        let drive = sample_drive("drv_eqp", "PlanDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("p1", "drv_eqp", "drv_eqp", "Dir", true),
                sample_node("f1", "drv_eqp", "p1", "dup.mkv", false),
                sample_node("f2", "drv_eqp", "p1", "dup.mkv", false),
            ],
        )
        .unwrap();

        let conn = db.read_conn();

        let explain = |sql: &str| -> Vec<String> {
            let mut stmt = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {}", sql))
                .unwrap();
            stmt.query_map(params!["drv_eqp"], |r| r.get::<_, String>(3))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };

        // 1. Duplicate group aggregation must use covering partial index without table scan or temp B-tree
        let dup_plan = explain(
            "SELECT parent_id, name, is_dir
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0 AND id != ?1
             GROUP BY parent_id, name, is_dir
             HAVING COUNT(*) > 1",
        );
        let dup_plan_joined = dup_plan.join(" | ");
        assert!(
            dup_plan_joined.contains("USING COVERING INDEX idx_nodes_drive_active_parent_name_dir"),
            "duplicate aggregation should use covering partial index; plan was: {}",
            dup_plan_joined
        );
        assert!(
            !dup_plan_joined.contains("SCAN gd_nodes")
                && !dup_plan_joined.contains("USE TEMP B-TREE FOR GROUP BY"),
            "duplicate aggregation must avoid full table scan and temp B-tree; plan was: {}",
            dup_plan_joined
        );

        // 2. Standalone zero-byte count must use partial zero-byte index
        let zb_plan = explain(
            "SELECT COUNT(*)
             FROM gd_nodes
             WHERE drive_id = ?1
               AND trashed = 0
               AND id != ?1
               AND is_dir = 0
               AND size = 0
               AND shortcut_target_id = ''
               AND mime_type NOT GLOB 'application/vnd.google-apps.*'",
        );
        let zb_plan_joined = zb_plan.join(" | ");
        assert!(
            zb_plan_joined.contains("USING COVERING INDEX idx_nodes_drive_active_zero_files"),
            "zero-byte count should use covering partial index; plan was: {}",
            zb_plan_joined
        );

        // 3. Direct child count for matched duplicate dir IDs must use covering partial index
        let mut child_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0 AND id != ?1",
            )
            .unwrap();
        let child_plan: Vec<String> = child_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let child_plan_joined = child_plan.join(" | ");
        assert!(
            child_plan_joined
                .contains("USING COVERING INDEX idx_nodes_drive_active_parent_name_dir"),
            "direct child count should use covering partial index; plan was: {}",
            child_plan_joined
        );

        // 4. Full recursive non_empty CTE query must drive from `ne` and seek `gd_nodes` by primary key
        let non_empty_plan = explain(
            "WITH RECURSIVE non_empty(id) AS (
                SELECT DISTINCT parent_id
                FROM gd_nodes
                WHERE drive_id = ?1
                  AND trashed = 0
                  AND id != ?1
                  AND is_dir = 0
                  AND parent_id != ''
                UNION
                SELECT g.parent_id
                FROM non_empty ne
                CROSS JOIN gd_nodes g ON g.id = ne.id
                WHERE g.drive_id = ?1
                  AND g.trashed = 0
                  AND g.is_dir = 1
                  AND g.id != ?1
                  AND g.parent_id != ''
             )
             SELECT COUNT(*)
             FROM gd_nodes d
             LEFT JOIN non_empty ne ON ne.id = d.id
             WHERE d.drive_id = ?1
               AND d.trashed = 0
               AND d.is_dir = 1
               AND d.id != ?1
               AND ne.id IS NULL",
        );
        let non_empty_plan_joined = non_empty_plan.join(" | ");
        let scan_ne_pos = non_empty_plan_joined.find("SCAN ne");
        let search_g_pk_pos =
            non_empty_plan_joined.find("SEARCH g USING INDEX sqlite_autoindex_gd_nodes_1 (id=?)");
        assert!(
            matches!((scan_ne_pos, search_g_pk_pos), (Some(a), Some(b)) if a < b),
            "recursive non_empty CTE must SCAN ne before seeking g by primary key; plan was: {}",
            non_empty_plan_joined
        );

        // 5. Full dup_groups member join must drive from `d` and seek `g` via idx_nodes_drive_active_parent_name_dir
        let dup_join_plan = explain(
            "WITH dup_groups AS (
                SELECT parent_id, name, is_dir
                FROM gd_nodes
                WHERE drive_id = ?1 AND trashed = 0 AND id != ?1
                GROUP BY parent_id, name, is_dir
                HAVING COUNT(*) > 1
             )
             SELECT g.id, g.parent_id, g.name, g.mime_type, g.is_dir,
                    g.size, g.md5_checksum, g.modified_time, g.shortcut_target_id
             FROM dup_groups d
             CROSS JOIN gd_nodes g INDEXED BY idx_nodes_drive_active_parent_name_dir
               ON g.drive_id = ?1
              AND g.trashed = 0
              AND g.id != ?1
              AND g.parent_id = d.parent_id
              AND g.name = d.name
              AND g.is_dir = d.is_dir",
        );
        let dup_join_plan_joined = dup_join_plan.join(" | ");
        let scan_d_pos = dup_join_plan_joined.find("SCAN d");
        let search_g_idx_pos = dup_join_plan_joined
            .find("SEARCH g USING INDEX idx_nodes_drive_active_parent_name_dir");
        assert!(
            matches!((scan_d_pos, search_g_idx_pos), (Some(a), Some(b)) if a < b),
            "dup_groups join must SCAN d before seeking g via idx_nodes_drive_active_parent_name_dir; plan was: {}",
            dup_join_plan_joined
        );
        assert!(
            !dup_join_plan_joined.contains("AUTOMATIC COVERING INDEX"),
            "dup_groups join must not create an automatic covering index; plan was: {}",
            dup_join_plan_joined
        );

        // 6. browse_children must use parent-scoped partial index with no temporary B-tree
        let mut browse_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
                 WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
                 ORDER BY is_dir DESC, name ASC
                 LIMIT 1000",
            )
            .unwrap();
        let browse_plan: Vec<String> = browse_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let browse_plan_joined = browse_plan.join(" | ");
        assert!(
            browse_plan_joined.contains("USING INDEX idx_nodes_drive_parent_dir_name (drive_id=? AND parent_id=?)"),
            "browse_children should use idx_nodes_drive_parent_dir_name with (drive_id=? AND parent_id=?); plan was: {}",
            browse_plan_joined
        );
        assert!(
            !browse_plan_joined.contains("USE TEMP B-TREE"),
            "browse_children must avoid temporary B-tree; plan was: {}",
            browse_plan_joined
        );

        // 7. list_subtree_files_with_rel_path must use parent-scoped partial index with no temporary B-tree
        let mut subtree_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 WITH RECURSIVE sub(id, drive_id, parent_id, name, mime_type, is_dir, size,
                                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed) AS (
                     SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                            g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                     FROM gd_nodes g
                     WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                     UNION ALL
                     SELECT c.id, c.drive_id, c.parent_id, c.name, c.mime_type, c.is_dir, c.size,
                            c.md5_checksum, c.modified_time, c.shortcut_target_id, c.shortcut_target_mime, c.trashed
                     FROM gd_nodes c
                     JOIN sub s ON c.parent_id = s.id
                     WHERE c.trashed = 0
                 )
                 SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM sub",
            )
            .unwrap();
        let subtree_plan: Vec<String> = subtree_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let subtree_plan_joined = subtree_plan.join(" | ");
        assert!(
            subtree_plan_joined.contains("USING INDEX idx_nodes_drive_parent_dir_name (drive_id=? AND parent_id=?)"),
            "list_subtree_files_with_rel_path should use idx_nodes_drive_parent_dir_name with (drive_id=? AND parent_id=?); plan was: {}",
            subtree_plan_joined
        );
        assert!(
            !subtree_plan_joined.contains("USE TEMP B-TREE"),
            "list_subtree_files_with_rel_path must avoid temporary B-tree; plan was: {}",
            subtree_plan_joined
        );
    }

    #[tokio::test]
    async fn test_inspect_duplicate_siblings_summary_concurrent_run_blocking() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_concurrent.db")).unwrap();
        let drive = sample_drive("drv_conc", "ConcDrive");
        db.upsert_drive(&drive).await.unwrap();

        let mut nodes = vec![sample_node(
            "dir_root_c",
            "drv_conc",
            "drv_conc",
            "Media",
            true,
        )];
        for i in 0..50usize {
            nodes.push(sample_node(
                &format!("unique_{}", i),
                "drv_conc",
                "dir_root_c",
                &format!("Unique_{}.mkv", i),
                false,
            ));
        }
        nodes.push(sample_node(
            "dup_1",
            "drv_conc",
            "dir_root_c",
            "Clash.mkv",
            false,
        ));
        nodes.push(sample_node(
            "dup_2",
            "drv_conc",
            "dir_root_c",
            "Clash.mkv",
            false,
        ));
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let concurrency = READER_POOL_SIZE * 3; // 18 concurrent requests > 6 reader pool connections
        let mut join_set = tokio::task::JoinSet::new();
        for _ in 0..concurrency {
            let db_c = db.clone();
            join_set.spawn(async move {
                let summary = db_c
                    .run_blocking(|db| db.inspect_duplicate_siblings_summary("drv_conc", false))
                    .await
                    .unwrap();
                assert_eq!(summary.total_duplicate_groups, 1);
                assert_eq!(summary.groups.len(), 1);
                assert_eq!(summary.groups[0].parent_path, "/ConcDrive/Media");
            });
        }

        // Concurrent writer updating unrelated kv entries while duplicate inspections run
        let db_w = db.clone();
        join_set.spawn(async move {
            db_w.run_blocking_write(|db| {
                for i in 0..20 {
                    db.set_kv("dup_conc_tick", &format!("{}", i))?;
                }
                Ok(())
            })
            .await
            .unwrap();
        });

        while let Some(res) = join_set.join_next().await {
            res.expect("concurrent duplicate inspection task must succeed");
        }
    }

    #[tokio::test]
    async fn test_record_self_uploads_and_upsert_nodes_atomic_batch() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("batch_upload.db")).unwrap();
        let drive = sample_drive("drv_up", "UploadDrive");
        db.upsert_drive(&drive).await.unwrap();

        let n1 = CloudNode {
            md5_checksum: "md5_1".to_string(),
            ..sample_node("meta_1", "drv_up", "drv_up", "a.nfo", false)
        };
        let n2 = CloudNode {
            md5_checksum: "md5_2".to_string(),
            ..sample_node("meta_2", "drv_up", "drv_up", "b.nfo", false)
        };
        let nodes = vec![n1.clone(), n2.clone()];

        db.run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&nodes))
            .await
            .unwrap();

        let (got1, got2, self1, self2) = db
            .run_blocking(|bdb| {
                Ok((
                    bdb.get_node("meta_1")?,
                    bdb.get_node("meta_2")?,
                    bdb.is_self_upload("meta_1", "md5_1")?,
                    bdb.is_self_upload("meta_2", "md5_2")?,
                ))
            })
            .await
            .unwrap();
        assert!(got1.is_some());
        assert!(got2.is_some());
        assert!(self1);
        assert!(self2);

        // Inject a SQLite trigger failure on the 2nd node in a batch and verify full rollback.
        {
            let conn = db.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_meta_bad BEFORE INSERT ON gd_nodes
                 WHEN NEW.id = 'meta_bad'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected_node_fail');
                 END;",
            )
            .unwrap();
        }
        let n3 = CloudNode {
            md5_checksum: "md5_3".to_string(),
            ..sample_node("meta_3", "drv_up", "drv_up", "c.nfo", false)
        };
        let n_bad = CloudNode {
            md5_checksum: "md5_bad".to_string(),
            ..sample_node("meta_bad", "drv_up", "drv_up", "bad.nfo", false)
        };
        let failing_batch = vec![n3, n_bad];
        let err = db
            .run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&failing_batch))
            .await
            .expect_err("trigger failure must abort batch transaction");
        assert!(err.to_string().contains("injected_node_fail"));

        let (got3, self3) = db
            .run_blocking(|bdb| {
                Ok((
                    bdb.get_node("meta_3")?,
                    bdb.is_self_upload("meta_3", "md5_3")?,
                ))
            })
            .await
            .unwrap();
        assert!(
            got3.is_none(),
            "rolled-back node must not persist in gd_nodes"
        );
        assert!(!self3, "rolled-back self_upload must not persist");
    }

    #[test]
    fn test_get_drive_and_find_drive_by_channel_direct_select_and_index() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("drive_lookup.db")).unwrap();
        let bdb = db.blocking();

        let mut d1 = sample_drive("drv_1", "Alpha");
        d1.watch_channel_id = "ch_alpha".into();
        let mut d2 = sample_drive("drv_2", "Beta");
        d2.watch_channel_id = String::new();
        let mut d3 = sample_drive("drv_3", "Gamma");
        d3.watch_channel_id = "ch_gamma".into();
        bdb.upsert_drive(&d1).unwrap();
        bdb.upsert_drive(&d2).unwrap();
        bdb.upsert_drive(&d3).unwrap();

        let list_before = db
            .inner
            .query_stats
            .list_drives_calls
            .load(Ordering::Relaxed);
        assert_eq!(bdb.get_drive("drv_1").unwrap().unwrap().drive_name, "Alpha");
        assert!(bdb.get_drive("drv_missing").unwrap().is_none());

        assert_eq!(
            bdb.find_drive_by_channel("ch_gamma")
                .unwrap()
                .unwrap()
                .drive_id,
            "drv_3"
        );
        assert!(bdb.find_drive_by_channel("ch_missing").unwrap().is_none());
        assert!(
            bdb.find_drive_by_channel("").unwrap().is_none(),
            "empty channel_id must never match drives with empty watch_channel_id"
        );
        let list_after = db
            .inner
            .query_stats
            .list_drives_calls
            .load(Ordering::Relaxed);
        assert_eq!(
            list_before, list_after,
            "get_drive and find_drive_by_channel must not call list_drives()"
        );

        let conn = bdb.read_conn();
        let mut stmt = conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE watch_channel_id = ?1 LIMIT 1",
                DRIVE_SELECT_COLS
            ))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(params!["ch_gamma"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let plan_joined = plan.join(" | ");
        assert!(
            plan_joined.contains("USING INDEX idx_drives_watch_channel"),
            "find_drive_by_channel must use idx_drives_watch_channel; plan was: {}",
            plan_joined
        );
    }

    #[test]
    fn test_daily_counters_utc_day_boundaries_and_explain_query_plan() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("daily_bounds.db")).unwrap();
        let bdb = db.blocking();

        {
            let conn = bdb.lock_writer();
            let history_rows = [
                ("2026-06-14T23:59:59.999999999+00:00", "t1"),
                ("2026-06-14T23:59:59.999Z", "t1"),
                ("2026-06-15T00:00:00+00:00", "t1"),
                ("2026-06-15T00:00:00Z", "t1"),
                ("2026-06-15T00:00:00.000001+00:00", "t1"),
                ("2026-06-15T12:34:56.789Z", "t1"),
                ("2026-06-15T23:59:59.999999+00:00", "t1"),
                ("2026-06-16T00:00:00+00:00", "t1"),
                ("2026-06-16T00:00:00Z", "t1"),
                ("2026-06-16T00:00:00.000001+00:00", "t1"),
            ];
            for (ts, tid) in history_rows {
                conn.execute(
                    "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, '{}')",
                    params![ts, tid],
                )
                .unwrap();
            }

            let activity_rows = [
                ("2026-06-14T23:59:59.999999+00:00", "added"),
                ("2026-06-15T00:00:00+00:00", "added"),
                ("2026-06-15T00:00:00Z", "updated"),
                ("2026-06-15T00:00:00.000001+00:00", "deleted"),
                ("2026-06-15T23:59:59.999999Z", "folder_deleted"),
                ("2026-06-16T00:00:00+00:00", "added"),
                ("2026-06-16T00:00:00Z", "deleted"),
            ];
            for (ts, action) in activity_rows {
                conn.execute(
                    "INSERT INTO media_activity (
                        created_at, task_id, task_name, action, media_title
                     ) VALUES (?1, 't1', 'Task', ?2, 'Show')",
                    params![ts, action],
                )
                .unwrap();
            }
        }

        let target_now = DateTime::parse_from_rfc3339("2026-06-15T15:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let (today_runs, total_runs) = bdb.count_completed_runs_at(target_now).unwrap();
        assert_eq!(
            today_runs, 5,
            "exact 5 sync_history rows fall on 2026-06-15 UTC"
        );
        assert_eq!(total_runs, 10);

        let (added, deleted) = bdb.count_today_media_activities_at(target_now).unwrap();
        assert_eq!(
            added, 2,
            "exact 2 added/updated media_activity rows fall on 2026-06-15 UTC"
        );
        assert_eq!(
            deleted, 2,
            "exact 2 deleted/folder_deleted media_activity rows fall on 2026-06-15 UTC"
        );

        // Verify EXPLAIN QUERY PLAN uses idx_sync_history_created and idx_media_activity_created
        let (day_start, next_day_start) = utc_day_bounds(target_now);
        let conn = bdb.read_conn();

        let mut hist_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
            )
            .unwrap();
        let hist_plan: Vec<String> = hist_stmt
            .query_map(params![&day_start, &next_day_start], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let hist_plan_joined = hist_plan.join(" | ");
        assert!(
            hist_plan_joined.contains("idx_sync_history_created"),
            "count_completed_runs must use idx_sync_history_created; plan was: {}",
            hist_plan_joined
        );

        let mut act_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT
                     COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                     COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
                 FROM media_activity
                 WHERE created_at >= ?1 AND created_at < ?2",
            )
            .unwrap();
        let act_plan: Vec<String> = act_stmt
            .query_map(params![&day_start, &next_day_start], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let act_plan_joined = act_plan.join(" | ");
        assert!(
            act_plan_joined.contains("idx_media_activity_created"),
            "count_today_media_activities must use idx_media_activity_created; plan was: {}",
            act_plan_joined
        );
    }

    #[test]
    fn test_batched_self_uploads_and_nodes_with_paths_over_500_chunking() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("batch_lookup.db")).unwrap();
        let bdb = db.blocking();

        // Empty input handling
        assert!(bdb.get_self_upload_md5s_batch(&[]).unwrap().is_empty());
        assert!(bdb.get_nodes_with_paths_batch(&[]).unwrap().is_empty());

        let drive = sample_drive("drv_batch", "BatchDrive");
        bdb.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("dir_movies", "drv_batch", "drv_batch", "Movies", true),
            sample_node("dir_sub", "drv_batch", "dir_movies", "2026", true),
        ];
        // Insert 620 alive files (> 500 chunk boundary) + 1 trashed file + 1 orphan file
        let mut query_ids: Vec<String> = Vec::new();
        for i in 0..620usize {
            let id = format!("file_{:04}", i);
            let mut n = sample_node(
                &id,
                "drv_batch",
                "dir_sub",
                &format!("ep_{:04}.mkv", i),
                false,
            );
            n.md5_checksum = format!("md5_{:04}", i);
            nodes.push(n);
            query_ids.push(id.clone());
            if i % 2 == 0 {
                bdb.record_self_upload(&id, &format!("md5_{:04}", i))
                    .unwrap();
            }
        }
        let mut trashed_node =
            sample_node("file_trashed", "drv_batch", "dir_sub", "old.mkv", false);
        trashed_node.trashed = true;
        nodes.push(trashed_node);
        nodes.push(sample_node(
            "file_orphan",
            "drv_batch",
            "missing_parent",
            "orphan.mkv",
            false,
        ));
        bdb.replace_drive_tree(&drive, &nodes).unwrap();

        // Include duplicates, root, trashed, orphan, and non-existent IDs
        query_ids.push("file_0000".into());
        query_ids.push("file_0619".into());
        query_ids.push("drv_batch".into());
        query_ids.push("file_trashed".into());
        query_ids.push("file_orphan".into());
        query_ids.push("does_not_exist".into());
        let id_refs: Vec<&str> = query_ids.iter().map(|s| s.as_str()).collect();

        // 1. Batched self_uploads parity
        let stored_md5s = bdb.get_self_upload_md5s_batch(&id_refs).unwrap();
        assert_eq!(stored_md5s.len(), 310);
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            "md5_0000"
        ));
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            ""
        ));
        assert!(!BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            "wrong_md5"
        ));
        assert!(!BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0001",
            "md5_0001"
        ));
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0618",
            "md5_0618"
        ));

        // 2. Batched get_nodes_with_paths parity
        let snapshots = bdb.get_nodes_with_paths_batch(&id_refs).unwrap();
        assert_eq!(snapshots.len(), 623); // 620 alive + root + trashed + orphan
        assert!(!snapshots.contains_key("does_not_exist"));

        let (n0, p0) = snapshots.get("file_0000").unwrap();
        assert_eq!(n0.name, "ep_0000.mkv");
        assert_eq!(p0.as_deref(), Some("/BatchDrive/Movies/2026/ep_0000.mkv"));

        let (n619, p619) = snapshots.get("file_0619").unwrap();
        assert_eq!(n619.name, "ep_0619.mkv");
        assert_eq!(p619.as_deref(), Some("/BatchDrive/Movies/2026/ep_0619.mkv"));

        let (_, proot) = snapshots.get("drv_batch").unwrap();
        assert_eq!(proot.as_deref(), Some("/BatchDrive"));

        let (nt, pt) = snapshots.get("file_trashed").unwrap();
        assert!(nt.trashed);
        assert!(pt.is_none(), "trashed node must resolve to None path");

        let (no, po) = snapshots.get("file_orphan").unwrap();
        assert_eq!(no.parent_id, "missing_parent");
        assert!(po.is_none(), "orphan node must resolve to None path");
    }
}
