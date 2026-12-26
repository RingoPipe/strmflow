use crate::job_control::JobControl;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Acquires an owned semaphore permit while honoring pause/cancel controls.
/// Parks permit-free while paused, races cancellation against permit acquisition,
/// and drops the permit to re-park if a pause arrives during acquisition.
pub(in crate::engine) async fn acquire_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    let Some(ctrl) = control else {
        return Ok(Some(sem.clone().acquire_owned().await?));
    };
    loop {
        if ctrl.wait_if_paused_or_cancelled().await {
            return Ok(None);
        }
        let permit = tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Ok(None),
            res = sem.clone().acquire_owned() => res?,
        };
        if ctrl.is_cancelled() {
            drop(permit);
            return Ok(None);
        }
        if ctrl.is_paused() {
            drop(permit);
            continue;
        }
        return Ok(Some(permit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn acquire_permit_cancellable_returns_none_when_cancelled_before_or_during_wait() {
        let sem = Arc::new(Semaphore::new(1));
        let pre_cancelled = JobControl::new();
        pre_cancelled.cancel();
        let res = acquire_permit_cancellable(&sem, Some(&pre_cancelled))
            .await
            .unwrap();
        assert!(res.is_none());
        assert_eq!(sem.available_permits(), 1);

        let held = sem.clone().acquire_owned().await.unwrap();
        let ctrl = Arc::new(JobControl::new());
        let ctrl_bg = Arc::clone(&ctrl);
        let cancel_task = tokio::spawn(async move {
            ctrl_bg.cancel();
        });
        let waited = acquire_permit_cancellable(&sem, Some(&ctrl)).await.unwrap();
        cancel_task.await.unwrap();
        assert!(waited.is_none());
        drop(held);
        assert_eq!(sem.available_permits(), 1);
    }

    #[tokio::test]
    async fn acquire_permit_cancellable_succeeds_without_control() {
        let sem = Arc::new(Semaphore::new(1));
        let permit = acquire_permit_cancellable(&sem, None)
            .await
            .unwrap()
            .expect("permit must be acquired");
        assert_eq!(sem.available_permits(), 0);
        drop(permit);
        assert_eq!(sem.available_permits(), 1);
    }
}
