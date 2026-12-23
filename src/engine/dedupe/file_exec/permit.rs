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
