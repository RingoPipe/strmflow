use crate::engine::{wait_for_shutdown, SyncCoordinator};
use crate::job_control::JobControl;
use std::sync::Arc;

pub(super) struct TransferShutdownGuard {
    control: Arc<JobControl>,
    watcher: Option<tokio::task::JoinHandle<()>>,
}

impl TransferShutdownGuard {
    pub(super) fn new(coord: &SyncCoordinator) -> Self {
        let control = Arc::new(JobControl::new());
        if coord.is_shutting_down() {
            control.cancel();
            return Self {
                control,
                watcher: None,
            };
        }
        let mut rx = coord.shutdown_rx();
        let ctrl_bg = Arc::clone(&control);
        let watcher = tokio::spawn(async move {
            wait_for_shutdown(&mut rx).await;
            ctrl_bg.cancel();
        });
        Self {
            control,
            watcher: Some(watcher),
        }
    }

    pub(super) fn control_arc(&self) -> Arc<JobControl> {
        Arc::clone(&self.control)
    }
}

impl Drop for TransferShutdownGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.watcher.take() {
            handle.abort();
        }
    }
}
