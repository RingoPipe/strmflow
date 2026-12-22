use super::types::{BoundedWait, EmbyDeleteOutcome};
use crate::engine::{wait_for_shutdown, StrmDirLockGuard, SyncCoordinator};
use anyhow::{anyhow, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

impl SyncCoordinator {
    async fn acquire_emby_fs_permit_until(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        deadline: tokio::time::Instant,
        stage: &'static str,
    ) -> BoundedWait<tokio::sync::OwnedSemaphorePermit> {
        if self.is_shutting_down() {
            return BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown);
        }
        let mut shutdown_rx = self.shutdown_rx();
        tokio::select! {
            biased;
            _ = wait_for_shutdown(&mut shutdown_rx) => {
                BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown)
            }
            res = tokio::time::timeout_at(deadline, Arc::clone(blocking_fs_semaphore).acquire_owned()) => {
                match res {
                    Ok(Ok(permit)) => BoundedWait::Ready(permit),
                    Ok(Err(_)) => BoundedWait::Outcome(EmbyDeleteOutcome::SemaphoreClosed),
                    Err(_) => BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut { stage }),
                }
            }
        }
    }

    pub(in crate::engine) async fn run_emby_blocking_with_timeout<T, F>(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        timeout: Duration,
        permit_stage: &'static str,
        exec_stage: &'static str,
        join_err_label: &'static str,
        f: F,
    ) -> Result<BoundedWait<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let deadline = tokio::time::Instant::now() + timeout;
        let permit = match self
            .acquire_emby_fs_permit_until(blocking_fs_semaphore, deadline, permit_stage)
            .await
        {
            BoundedWait::Ready(permit) => permit,
            BoundedWait::Outcome(outcome) => return Ok(BoundedWait::Outcome(outcome)),
        };

        if self.is_shutting_down() {
            return Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown));
        }

        let mut shutdown_rx = self.shutdown_rx();
        // Move the semaphore permit into the blocking task so it stays held if awaiting times out.
        let handle = tokio::task::spawn_blocking(move || {
            let _fs_permit = permit;
            f()
        });

        tokio::select! {
            biased;
            _ = wait_for_shutdown(&mut shutdown_rx) => {
                Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown))
            }
            res = tokio::time::timeout_at(deadline, handle) => {
                match res {
                    Ok(Ok(value)) => Ok(BoundedWait::Ready(value)),
                    Ok(Err(join_err)) => Err(anyhow!("{}: {}", join_err_label, join_err)),
                    Err(_) => Ok(BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut {
                        stage: exec_stage,
                    })),
                }
            }
        }
    }

    pub(super) async fn run_emby_blocking<T, F>(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        permit_stage: &'static str,
        exec_stage: &'static str,
        join_err_label: &'static str,
        f: F,
    ) -> Result<BoundedWait<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.run_emby_blocking_with_timeout(
            blocking_fs_semaphore,
            self.blocking_fs_interactive_timeout(),
            permit_stage,
            exec_stage,
            join_err_label,
            f,
        )
        .await
    }

    pub(super) async fn lock_emby_strm_dirs_bounded(
        &self,
        lock_dirs: &[PathBuf],
    ) -> Result<BoundedWait<StrmDirLockGuard>> {
        if self.is_shutting_down() {
            return Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown));
        }
        let mut shutdown_rx = self.shutdown_rx();
        let timeout_dur = self.blocking_fs_interactive_timeout();
        tokio::select! {
            biased;
            _ = wait_for_shutdown(&mut shutdown_rx) => {
                Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown))
            }
            res = tokio::time::timeout(
                timeout_dur,
                self.lock_for_strm_dirs_cancellable(lock_dirs, None),
            ) => match res {
                Ok(Ok(guard)) => Ok(BoundedWait::Ready(guard)),
                Ok(Err(err)) => Err(err),
                Err(_) => Ok(BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut {
                    stage: "strm_dir_lock",
                })),
            }
        }
    }
}
