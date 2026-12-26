use super::cancel::CancelOnDrop;
use super::policy::{
    format_timeout_budget, BlockingFsTier, BLOCKING_FS_TIMEOUT_PREFIX,
    BLOCKING_FS_UNAVAILABLE_PREFIX,
};
use crate::engine::SyncCoordinator;
use anyhow::{bail, Result};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const MAX_SAFE_DEADLINE_BUDGET: Duration = Duration::from_secs(86_400);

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
    let now = tokio::time::Instant::now();
    let deadline = now
        .checked_add(timeout_dur)
        .unwrap_or_else(|| now + MAX_SAFE_DEADLINE_BUDGET);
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
