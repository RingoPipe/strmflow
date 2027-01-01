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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn detached_for_delivery_closes_notify_runtime_and_rejects_deferred_tasks() {
        let dispatcher = IntegrationDispatcher::new().unwrap();
        assert!(!dispatcher.is_notify_closed());

        let detached = dispatcher.detached_for_delivery();
        assert!(detached.is_notify_closed());
        assert!(!detached.spawn_deferred_subtitle_task(async {}));

        dispatcher.wechat_token_cache.write().insert(
            crate::integrations::wechat::WeChatTokenKey {
                proxy: "http://127.0.0.1:8080".to_string(),
                corpid: "corp".to_string(),
                appsecret: "sec".to_string(),
            },
            crate::integrations::wechat::CachedWeChatToken {
                access_token: "tok".to_string(),
                expires_at: std::time::Instant::now() + Duration::from_secs(600),
            },
        );
        dispatcher.update_outbound_policy(true, &["192.168.1.10".to_string()]);
        assert!(dispatcher.wechat_token_cache.read().is_empty());
        assert!(dispatcher
            .validate_outbound_url("http://127.0.0.1:8080/hook")
            .is_err());
        assert!(detached
            .validate_outbound_url("http://127.0.0.1:8080/hook")
            .is_err());
        assert!(detached
            .validate_outbound_url("http://192.168.1.10:8080/hook")
            .is_ok());
    }

    #[tokio::test]
    async fn spawn_deferred_subtitle_task_runs_and_rejects_after_shutdown() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let dispatcher = IntegrationDispatcher::new().unwrap().with_shutdown_rx(rx);

        let ran = Arc::new(AtomicBool::new(false));
        let ran_clone = Arc::clone(&ran);
        assert!(dispatcher.spawn_deferred_subtitle_task(async move {
            ran_clone.store(true, Ordering::SeqCst);
        }));

        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
        assert!(ran.load(Ordering::SeqCst));
        assert!(dispatcher.is_notify_closed());

        tx.send_replace(true);
        assert!(!dispatcher.spawn_deferred_subtitle_task(async {}));
    }
}
