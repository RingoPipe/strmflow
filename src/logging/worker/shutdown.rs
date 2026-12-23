use super::command::{LogWriterCommand, DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT};
use super::handle::AsyncLogWriter;
use std::time::Duration;
use tokio::sync::oneshot;

impl AsyncLogWriter {
    pub async fn shutdown(&self) {
        let _ = self
            .shutdown_with_timeout(DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT)
            .await;
    }

    pub async fn shutdown_with_timeout(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        let remaining = || deadline.saturating_duration_since(tokio::time::Instant::now());
        let mut timed_out = false;

        if let Some(tx_cmd) = self.inner.tx.as_ref() {
            let (tx, rx) = oneshot::channel();
            match tokio::time::timeout(remaining(), tx_cmd.send(LogWriterCommand::Shutdown(tx)))
                .await
            {
                Ok(Ok(())) => {
                    if tokio::time::timeout(remaining(), rx).await.is_err() {
                        timed_out = true;
                        tracing::warn!(
                            "Timed out waiting for AsyncLogWriter shutdown acknowledgment after {:?}",
                            timeout
                        );
                    }
                }
                Ok(Err(_)) => {}
                Err(_) => {
                    timed_out = true;
                    tracing::warn!(
                        "Timed out sending shutdown command to AsyncLogWriter after {:?}",
                        timeout
                    );
                }
            }
        }

        let handle = self.inner.handle.lock().take();
        if let Some(handle) = handle {
            let join_budget = remaining();
            if join_budget.is_zero() {
                tracing::warn!(
                    "AsyncLogWriter shutdown budget ({:?}) exhausted before joining worker thread; detaching stalled worker thread",
                    timeout
                );
                return false;
            }
            let (done_tx, done_rx) = oneshot::channel::<()>();
            let join_spawn = std::thread::Builder::new()
                .name("strmflow-log-join".into())
                .spawn(move || {
                    let _ = handle.join();
                    let _ = done_tx.send(());
                });
            match join_spawn {
                Ok(_join_thread) => match tokio::time::timeout(join_budget, done_rx).await {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => {
                        tracing::warn!(
                            "AsyncLogWriter worker thread join helper exited unexpectedly"
                        );
                        return false;
                    }
                    Err(_) => {
                        tracing::warn!(
                            "Timed out joining AsyncLogWriter worker thread after {:?}; detaching stalled worker thread",
                            timeout
                        );
                        return false;
                    }
                },
                Err(err) => {
                    tracing::warn!(
                        "Failed to spawn AsyncLogWriter join helper thread: {}; detaching worker thread",
                        err
                    );
                    return false;
                }
            }
        }

        !timed_out
    }
}
