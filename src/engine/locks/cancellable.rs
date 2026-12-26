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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn sleep_cancellable_completes_or_aborts_on_cancellation() {
        sleep_cancellable(Duration::from_millis(1), None)
            .await
            .expect("sleep without control should succeed");

        let pre_cancelled = JobControl::new();
        pre_cancelled.cancel();
        let err = sleep_cancellable(Duration::from_secs(60), Some(&pre_cancelled))
            .await
            .expect_err("pre-cancelled sleep must fail immediately");
        assert!(err.to_string().contains("任务已取消"));

        let ctrl = Arc::new(JobControl::new());
        let cancel_trigger = ctrl.clone();
        let handle = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            cancel_trigger.cancel();
        });
        let err = sleep_cancellable(Duration::from_secs(60), Some(ctrl.as_ref()))
            .await
            .expect_err("in-flight sleep must abort when cancelled");
        assert!(err.to_string().contains("任务已取消"));
        handle.await.expect("canceller task should join");
    }

    #[tokio::test]
    async fn lock_mutex_cancellable_honors_cancel_and_handoff() {
        let mutex = Arc::new(tokio::sync::Mutex::new(()));

        {
            let _g = lock_mutex_cancellable(&mutex, None)
                .await
                .expect("uncancellable lock should succeed");
        }

        let pre_cancelled = JobControl::new();
        pre_cancelled.cancel();
        let err = lock_mutex_cancellable(&mutex, Some(&pre_cancelled))
            .await
            .expect_err("pre-cancelled lock must fail even when mutex is free");
        assert!(err.to_string().contains("任务已取消"));

        let held = mutex.lock().await;
        let ctrl = Arc::new(JobControl::new());
        let trigger = ctrl.clone();
        let canceller = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            trigger.cancel();
        });
        let err = lock_mutex_cancellable(&mutex, Some(ctrl.as_ref()))
            .await
            .expect_err("contended lock must abort on cancellation");
        assert!(err.to_string().contains("任务已取消"));
        canceller.await.expect("canceller task should join");
        drop(held);

        let active_ctrl = JobControl::new();
        let _g = lock_mutex_cancellable(&mutex, Some(&active_ctrl))
            .await
            .expect("unlocked mutex should be acquired after holder drops");
    }

    #[tokio::test]
    async fn lock_mutex_owned_cancellable_honors_cancel_and_handoff() {
        let mutex = Arc::new(tokio::sync::Mutex::new(()));

        let pre_cancelled = JobControl::new();
        pre_cancelled.cancel();
        let err = lock_mutex_owned_cancellable(mutex.clone(), Some(&pre_cancelled))
            .await
            .expect_err("pre-cancelled owned lock must fail immediately");
        assert!(err.to_string().contains("任务已取消"));

        let held = mutex.clone().lock_owned().await;
        let ctrl = Arc::new(JobControl::new());
        let trigger = ctrl.clone();
        let waiter_mutex = mutex.clone();
        let waiter_ctrl = ctrl.clone();
        let waiter = tokio::spawn(async move {
            lock_mutex_owned_cancellable(waiter_mutex, Some(waiter_ctrl.as_ref())).await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        trigger.cancel();
        let err = waiter
            .await
            .expect("waiter task should join")
            .expect_err("contended owned lock must abort on cancellation");
        assert!(err.to_string().contains("任务已取消"));

        let active_ctrl = Arc::new(JobControl::new());
        let waiter_mutex = mutex.clone();
        let waiter_ctrl = active_ctrl.clone();
        let waiter = tokio::spawn(async move {
            lock_mutex_owned_cancellable(waiter_mutex, Some(waiter_ctrl.as_ref())).await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        drop(held);
        let _acquired = waiter
            .await
            .expect("waiter task should join")
            .expect("owned lock should succeed after holder drops");
    }
}
