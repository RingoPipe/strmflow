use crate::engine::{
    SyncCoordinator, DEFAULT_BLOCKING_FS_BULK_TIMEOUT, DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT,
};
use anyhow::{anyhow, bail, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const BLOCKING_FS_INTERACTIVE_TIMEOUT: Duration = DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT;
pub const BLOCKING_FS_BULK_TIMEOUT: Duration = DEFAULT_BLOCKING_FS_BULK_TIMEOUT;

pub const BLOCKING_FS_TIMEOUT_PREFIX: &str = "文件系统超时：";
pub const BLOCKING_FS_UNAVAILABLE_PREFIX: &str = "文件系统不可用：";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockingFsTier {
    Interactive,
    Bulk,
}

impl BlockingFsTier {
    fn timeout_for(self, coord: &SyncCoordinator) -> Duration {
        match self {
            Self::Interactive => coord.blocking_fs_interactive_timeout(),
            Self::Bulk => coord.blocking_fs_bulk_timeout(),
        }
    }
}

pub fn is_blocking_fs_timeout_error(msg: &str) -> bool {
    msg.starts_with(BLOCKING_FS_TIMEOUT_PREFIX)
}

pub fn is_blocking_fs_unavailable_error(msg: &str) -> bool {
    msg.starts_with(BLOCKING_FS_UNAVAILABLE_PREFIX)
}

pub(crate) fn blocking_fs_cancelled_error(task_label: &str) -> anyhow::Error {
    anyhow!(
        "{}{}已超时中止，请检查挂载点是否响应正常",
        BLOCKING_FS_TIMEOUT_PREFIX,
        task_label
    )
}

pub(crate) fn check_blocking_fs_cancelled(cancel: &AtomicBool, task_label: &str) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(blocking_fs_cancelled_error(task_label));
    }
    Ok(())
}

struct CancelOnDrop {
    flag: Arc<AtomicBool>,
    armed: bool,
}

impl CancelOnDrop {
    fn new(flag: Arc<AtomicBool>) -> Self {
        Self { flag, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.flag.store(true, Ordering::Release);
        }
    }
}

fn format_timeout_budget(timeout: Duration) -> String {
    let secs = timeout.as_secs();
    if secs > 0 && timeout.subsec_millis() == 0 {
        format!("{}s", secs)
    } else {
        format!("{}ms", timeout.as_millis())
    }
}

pub async fn run_blocking_fs<T, F>(
    coord: &SyncCoordinator,
    tier: BlockingFsTier,
    task_label: &'static str,
    f: F,
) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    run_blocking_fs_cancellable(coord, tier, task_label, move |_cancel| f()).await
}

pub async fn run_blocking_fs_cancellable<T, F>(
    coord: &SyncCoordinator,
    tier: BlockingFsTier,
    task_label: &'static str,
    f: F,
) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(Arc<AtomicBool>) -> Result<T> + Send + 'static,
{
    let timeout_dur = tier.timeout_for(coord);
    let deadline = tokio::time::Instant::now() + timeout_dur;
    let sem = coord.blocking_fs_semaphore();

    let permit = match tokio::time::timeout_at(deadline, sem.acquire_owned()).await {
        Ok(Ok(permit)) => permit,
        Ok(Err(_)) => {
            bail!(
                "{}文件系统并发队列已关闭，无法执行{}",
                BLOCKING_FS_UNAVAILABLE_PREFIX,
                task_label
            );
        }
        Err(_) => {
            bail!(
                "{}文件系统并发队列繁忙，等待{}超时（{}）",
                BLOCKING_FS_UNAVAILABLE_PREFIX,
                task_label,
                format_timeout_budget(timeout_dur)
            );
        }
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = Arc::clone(&cancel);
    let mut cancel_guard = CancelOnDrop::new(cancel);

    let handle = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f(cancel_bg)
    });

    match tokio::time::timeout_at(deadline, handle).await {
        Ok(Ok(res)) => {
            cancel_guard.disarm();
            res
        }
        Ok(Err(join_err)) => {
            cancel_guard.disarm();
            bail!("{}任务异常: {}", task_label, join_err);
        }
        Err(_) => {
            drop(cancel_guard);
            bail!(
                "{}{}超时（{}），请检查本地目录或挂载点是否卡死",
                BLOCKING_FS_TIMEOUT_PREFIX,
                task_label,
                format_timeout_budget(timeout_dur)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use tokio::sync::Semaphore;

    fn build_test_coord(
        sem: Arc<Semaphore>,
        interactive: Duration,
        bulk: Duration,
    ) -> (tempfile::TempDir, SyncCoordinator) {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("blocking_fs_test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher)
            .with_disk_logging_disabled()
            .with_blocking_fs_semaphore(sem)
            .with_blocking_fs_timeouts(interactive, bulk);
        (tmp, coord)
    }

    #[tokio::test]
    async fn test_blocking_fs_runner_enforces_permits_and_maps_closed_or_saturated() {
        let sem = Arc::new(Semaphore::new(1));
        let (_tmp, coord) = build_test_coord(
            Arc::clone(&sem),
            Duration::from_millis(80),
            Duration::from_millis(200),
        );

        let held = Arc::clone(&sem).acquire_owned().await.unwrap();
        let sat_err = run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试饱和", || {
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(
            is_blocking_fs_unavailable_error(&sat_err.to_string()),
            "expected unavailable error for saturated semaphore, got: {}",
            sat_err
        );

        drop(held);
        let ok = run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试恢复", || {
            Ok(42)
        })
        .await
        .unwrap();
        assert_eq!(ok, 42);

        sem.close();
        let closed_err =
            run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试关闭", || {
                Ok(())
            })
            .await
            .unwrap_err();
        assert!(
            is_blocking_fs_unavailable_error(&closed_err.to_string()),
            "expected unavailable error for closed semaphore, got: {}",
            closed_err
        );
    }

    #[tokio::test]
    async fn test_blocking_fs_runner_keeps_permit_alive_and_sets_cancel_on_timeout() {
        let sem = Arc::new(Semaphore::new(1));
        let (_tmp, coord) = build_test_coord(
            Arc::clone(&sem),
            Duration::from_millis(60),
            Duration::from_millis(120),
        );

        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let observed_cancel = Arc::new(AtomicBool::new(false));
        let observed_cancel_bg = Arc::clone(&observed_cancel);

        let err = run_blocking_fs_cancellable(
            &coord,
            BlockingFsTier::Interactive,
            "测试阻塞超时",
            move |cancel| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                observed_cancel_bg.store(cancel.load(Ordering::Acquire), Ordering::Release);
                Ok(())
            },
        )
        .await
        .unwrap_err();

        entered_rx.await.unwrap();
        assert!(
            is_blocking_fs_timeout_error(&err.to_string()),
            "expected timeout error, got: {}",
            err
        );
        assert!(
            sem.try_acquire().is_err(),
            "permit must remain held while the timed-out blocking closure is still running"
        );

        release_tx.send(()).unwrap();
        let regained = tokio::time::timeout(Duration::from_secs(5), sem.acquire())
            .await
            .expect("permit must be released once blocking closure exits")
            .unwrap();
        drop(regained);
        assert!(
            observed_cancel.load(Ordering::Acquire),
            "cooperative cancellation flag must be set when timeout fires"
        );
    }
}
