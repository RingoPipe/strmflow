use crate::job_control::JobControl;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) async fn acquire_probe_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<OwnedSemaphorePermit>> {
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
