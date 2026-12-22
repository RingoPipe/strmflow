#![warn(clippy::too_many_lines)]

use super::pool::ReadConnSource;
use super::{BlockingReadDb, BlockingWriteDb, Database, DatabaseInner};
use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SQLITE_JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
pub const BULK_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const SQLITE_WRITER_BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
const WAL_CHECKPOINT_INTERRUPT_GRACE: Duration = Duration::from_millis(500);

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

fn run_cancellable_wal_checkpoint(
    db: &BlockingWriteDb,
    checkpoint_id: u64,
    busy_budget: Duration,
    timeout: Duration,
    cancelled: &Arc<AtomicBool>,
) -> Result<(i64, i64, i64)> {
    if cancelled.load(Ordering::Acquire) {
        anyhow::bail!("SQLite WAL checkpoint cancelled before execution");
    }
    let mut conn = db.lock_writer();
    {
        let mut state = db.read.inner.wal_checkpoint_state.lock();
        if cancelled.load(Ordering::Acquire) {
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
    let cancelled_busy = Arc::clone(cancelled);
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
        std::thread::sleep(Duration::from_millis(step_ms).min(left));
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
    if busy != 0 && (busy_timed_out.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire)) {
        anyhow::bail!("SQLite WAL checkpoint timed out after {:?}", timeout);
    }
    Ok((busy, log_frames, checkpointed_frames))
}

impl Database {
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

    pub async fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        self.run_blocking_write(|db| db.checkpoint_wal()).await
    }

    pub async fn checkpoint_wal_with_timeout(&self, timeout: Duration) -> Result<(i64, i64, i64)> {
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
        let busy_budget = if remaining > Duration::from_millis(20) {
            remaining.saturating_sub(Duration::from_millis(10))
        } else {
            (remaining / 2).max(Duration::from_millis(1))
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
            run_cancellable_wal_checkpoint(
                &db,
                checkpoint_id,
                busy_budget,
                timeout,
                &cancelled_worker,
            )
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

    pub async fn checkpoint_wal_best_effort(&self, reason: &str, timeout: Duration) -> bool {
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

impl BlockingWriteDb {
    pub fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        let conn = self.lock_writer();
        let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok((busy, log_frames, checkpointed_frames))
    }
}
