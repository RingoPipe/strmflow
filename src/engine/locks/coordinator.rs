use super::strm_dir::StrmDirLockGuard;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::Result;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

impl SyncCoordinator {
    /// Per-drive SQLite state lock (innermost lock).
    /// Lock ordering invariant (strict 4-lock hierarchy):
    ///   1. `drive_maintenance_locks` OR `drive_incremental_locks` (never nested with each other)
    ///   2. `strm_dir_locks` (multiple dirs always acquired in sorted lexicographical order)
    ///   3. `drive_locks` (ALWAYS innermost — never acquire any other lock while holding `drive_locks`)
    pub(crate) fn lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Acquires `strm_dir_locks` for a single output directory (serializing overlapping parent/child
    /// subtrees) with cooperative `JobControl` cancellation.
    /// Lock ordering invariant: ALWAYS acquire `strm_dir_locks` BEFORE `drive_locks`, and AFTER
    /// `drive_maintenance_locks` / `drive_incremental_locks`.
    #[cfg(test)]
    pub(in crate::engine) async fn lock_for_strm_dir_cancellable(
        &self,
        dir: &Path,
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks
            .lock_dirs_cancellable(&[dir.to_path_buf()], ctrl)
            .await
    }

    #[cfg(test)]
    pub(in crate::engine) fn try_lock_strm_dir(&self, dir: &Path) -> Option<StrmDirLockGuard> {
        self.strm_dir_locks.try_lock_dirs(&[dir.to_path_buf()])
    }

    /// Non-blocking attempt to atomically acquire `strm_dir_locks` for a set of output directories.
    /// Used by ready-first incremental scheduling to apply uncontended tasks immediately without
    /// waiting on unrelated locked tasks.
    pub(in crate::engine) fn try_lock_for_strm_dirs(
        &self,
        dirs: &[PathBuf],
    ) -> Option<StrmDirLockGuard> {
        self.strm_dir_locks.try_lock_dirs(dirs)
    }

    /// Atomically acquires `strm_dir_locks` for a set of output directories (deduplicated,
    /// parent-collapsed, and overlap-checked against active parent/child locks) with cooperative
    /// `JobControl` cancellation.
    pub(crate) async fn lock_for_strm_dirs_cancellable(
        &self,
        dirs: &[PathBuf],
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks.lock_dirs_cancellable(dirs, ctrl).await
    }

    /// Non-cancellable acquisition of `strm_dir_locks` for already-committed post-commit work
    /// so local deletes, STRM creates, and delete-ledger updates are never dropped mid-apply.
    pub(in crate::engine) async fn lock_for_strm_dirs(&self, dirs: &[PathBuf]) -> StrmDirLockGuard {
        self.strm_dir_locks
            .lock_dirs_cancellable(dirs, None)
            .await
            .expect("uncancellable strm_dir_locks acquisition cannot fail")
    }

    /// Per-drive maintenance lock serializing heavy full-tree pulls and cloud dedupe runs
    /// without blocking `drive_locks` for real-time webhooks or incremental syncs.
    /// Lock ordering invariant: ALWAYS acquire `drive_maintenance_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_maintenance_locks` with `drive_incremental_locks`.
    pub(crate) fn maintenance_lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_maintenance_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Per-drive incremental lock serializing overlapping incremental sync runs (e.g. bursty
    /// Google Push webhooks during an unlocked Rclone barrier wait) so they do not duplicate
    /// the same `[T0 -> T1]` fetch/notify cycle, while keeping `drive_locks` free for other
    /// drive operations.
    /// Lock ordering invariant: ALWAYS acquire `drive_incremental_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_incremental_locks` with `drive_maintenance_locks`.
    pub(in crate::engine) fn incremental_lock_for_drive(
        &self,
        drive_id: &str,
    ) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_incremental_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}
