use crate::job_control::JobControl;
use anyhow::{bail, Result};
use std::sync::Arc;

pub(in crate::engine) async fn sleep_cancellable(
    dur: std::time::Duration,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            _ = tokio::time::sleep(dur) => Ok(()),
        }
    } else {
        tokio::time::sleep(dur).await;
        Ok(())
    }
}

pub(in crate::engine) async fn lock_mutex_cancellable<'a>(
    mutex: &'a tokio::sync::Mutex<()>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::MutexGuard<'a, ()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock() => Ok(guard),
        }
    } else {
        Ok(mutex.lock().await)
    }
}

pub(in crate::engine) async fn lock_mutex_owned_cancellable(
    mutex: Arc<tokio::sync::Mutex<()>>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock_owned() => Ok(guard),
        }
    } else {
        Ok(mutex.lock_owned().await)
    }
}
