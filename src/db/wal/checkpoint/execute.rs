use super::super::super::pool::ReadConnSource;
use super::super::super::{BlockingReadDb, BlockingWriteDb, Database};
use super::super::guards::{
    ActiveWalCheckpointGuard, CancelWalCheckpointOnDrop, RestoreBusyTimeoutGuard,
};
use super::policy::{
    busy_retry_step, clamp_checkpoint_timeout, compute_busy_budget,
    should_report_checkpoint_timeout, WAL_CHECKPOINT_INTERRUPT_GRACE,
};
use anyhow::Result;
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn run_pragma_wal_checkpoint_truncate(conn: &Connection) -> Result<(i64, i64, i64)> {
    let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    Ok((busy, log_frames, checkpointed_frames))
}

pub(super) fn run_cancellable_wal_checkpoint(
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
    let busy_deadline = Instant::now().checked_add(busy_budget);
    let busy_timed_out = Arc::new(AtomicBool::new(false));
    let busy_timed_out_cb = Arc::clone(&busy_timed_out);
    let cancelled_busy = Arc::clone(cancelled);
    conn.busy_handler(Some(move |tries: i32| {
        if cancelled_busy.load(Ordering::Acquire) {
            return false;
        }
        let step = busy_retry_step(tries);
        let sleep_dur = match busy_deadline {
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    busy_timed_out_cb.store(true, Ordering::Release);
                    return false;
                }
                step.min(left)
            }
            None => step,
        };
        std::thread::sleep(sleep_dur);
        if cancelled_busy.load(Ordering::Acquire) {
            return false;
        }
        if busy_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            busy_timed_out_cb.store(true, Ordering::Release);
            return false;
        }
        true
    }))?;
    let _restore_busy_timeout = RestoreBusyTimeoutGuard(&conn);
    let (busy, log_frames, checkpointed_frames) = match run_pragma_wal_checkpoint_truncate(&conn) {
        Ok(res) => res,
        Err(err) => {
            if cancelled.load(Ordering::Acquire) {
                anyhow::bail!("SQLite WAL checkpoint cancelled: {err}");
            }
            if busy_timed_out.load(Ordering::Acquire) {
                anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}: {err}");
            }
            return Err(err);
        }
    };
    if should_report_checkpoint_timeout(
        busy,
        busy_timed_out.load(Ordering::Acquire),
        cancelled.load(Ordering::Acquire),
    ) {
        anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}");
    }
    Ok((busy, log_frames, checkpointed_frames))
}

impl Database {
    pub async fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        self.run_blocking_write(|db| db.checkpoint_wal()).await
    }

    pub async fn checkpoint_wal_with_timeout(&self, timeout: Duration) -> Result<(i64, i64, i64)> {
        if self.inner.writer_sem.is_closed() {
            anyhow::bail!("SQLite writer semaphore closed");
        }
        let effective_timeout = clamp_checkpoint_timeout(timeout);
        if effective_timeout.is_zero() {
            anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}");
        }
        let deadline = tokio::time::Instant::now()
            .checked_add(effective_timeout)
            .ok_or_else(|| anyhow::anyhow!("SQLite WAL checkpoint deadline overflow"))?;
        let wait_start = Instant::now();
        let permit = match tokio::time::timeout(
            effective_timeout,
            Arc::clone(&self.inner.writer_sem).acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => anyhow::bail!("SQLite writer semaphore closed"),
            Err(_) => {
                anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}");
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
            anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}");
        }

        let busy_budget = compute_busy_budget(remaining);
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
                join_res.map_err(|e| anyhow::anyhow!("Database blocking write task failed: {e}"))?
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
                anyhow::bail!("SQLite WAL checkpoint timed out after {timeout:?}")
            }
        }
    }
}

impl BlockingWriteDb {
    pub fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        let conn = self.lock_writer();
        run_pragma_wal_checkpoint_truncate(&conn)
    }
}
