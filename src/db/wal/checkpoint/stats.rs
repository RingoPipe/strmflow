use super::super::super::Database;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn wal_file_path(db_path: &Path) -> PathBuf {
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    PathBuf::from(wal_os)
}

pub(super) fn report_best_effort_checkpoint_result(
    reason: &str,
    result: Result<(i64, i64, i64)>,
) -> bool {
    match result {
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

impl Database {
    /// Returns the current SQLite WAL file size in bytes using a synchronous filesystem stat.
    pub fn wal_size_bytes(&self) -> u64 {
        std::fs::metadata(wal_file_path(&self.inner.db_path))
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Returns the current SQLite WAL file size in bytes without blocking Tokio worker threads.
    pub async fn wal_size_bytes_async(&self) -> u64 {
        tokio::fs::metadata(wal_file_path(&self.inner.db_path))
            .await
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub async fn checkpoint_wal_best_effort(&self, reason: &str, timeout: Duration) -> bool {
        report_best_effort_checkpoint_result(
            reason,
            self.checkpoint_wal_with_timeout(timeout).await,
        )
    }
}
