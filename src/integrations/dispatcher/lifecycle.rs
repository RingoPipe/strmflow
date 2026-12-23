use super::IntegrationDispatcher;
use std::time::Duration;

impl IntegrationDispatcher {
    pub fn with_shutdown_rx(self, shutdown_rx: tokio::sync::watch::Receiver<bool>) -> Self {
        self.notify_runtime.set_shutdown_rx(shutdown_rx);
        self
    }

    pub fn set_shutdown_rx(&self, shutdown_rx: tokio::sync::watch::Receiver<bool>) {
        self.notify_runtime.set_shutdown_rx(shutdown_rx);
    }

    pub(crate) fn shutdown_rx(&self) -> tokio::sync::watch::Receiver<bool> {
        self.notify_runtime.shutdown_rx()
    }

    pub(crate) fn is_notify_closed(&self) -> bool {
        self.notify_runtime.is_closed()
    }

    pub(crate) fn spawn_deferred_subtitle_task<F>(&self, fut: F) -> bool
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.deferred_subtitle_tasks.lock();
        crate::metrics::reap_join_set_finished(&mut tasks, "emby_subtitle_recheck", None);
        if self.notify_runtime.is_shutting_down() || self.notify_runtime.is_closed() {
            return false;
        }
        tasks.spawn(fut);
        true
    }

    pub async fn shutdown_drain(&self, timeout: Duration) -> bool {
        let notify_fut = self.notify_runtime.shutdown_drain(self, timeout);
        let subtitle_fut = async {
            let mut pending = std::mem::take(&mut *self.deferred_subtitle_tasks.lock());
            crate::metrics::drain_join_set(&mut pending, timeout, "emby_subtitle_recheck", None)
                .await
        };
        let (notify_ok, subtitle_ok) = tokio::join!(notify_fut, subtitle_fut);
        notify_ok && subtitle_ok
    }
}
