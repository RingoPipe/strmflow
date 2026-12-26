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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::disk::LogWriteEntry;
    use crate::logging::worker::handle::AsyncLogWriterInner;
    use parking_lot::Mutex;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn test_shutdown_with_zero_budget_on_full_channel_and_already_exited_worker() {
        // Full channel + Duration::ZERO hits send timeout and zero join budget without hanging.
        let (tx, _rx) = mpsc::channel(1);
        tx.try_send(LogWriterCommand::Write(LogWriteEntry {
            log_dir: PathBuf::from("/tmp"),
            date: "2026-05-01".to_string(),
            line: "fill".to_string(),
            max_size_bytes: 0,
        }))
        .unwrap();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let stalled_handle = std::thread::Builder::new()
            .name("test-zero-budget-log-worker".into())
            .spawn(move || {
                let _ = release_rx.recv();
            })
            .unwrap();
        let writer = AsyncLogWriter {
            inner: Arc::new(AsyncLogWriterInner {
                tx: Some(tx),
                handle: Mutex::new(Some(stalled_handle)),
                dropped_events: AtomicU64::new(0),
                write_errors: Arc::new(AtomicU64::new(0)),
            }),
        };
        assert!(!writer.shutdown_with_timeout(Duration::ZERO).await);
        assert!(writer.is_stopped());
        let _ = release_tx.send(());

        // Worker that already exited (dropped receiver) completes shutdown cleanly and returns true.
        let (tx_closed, rx_closed) = mpsc::channel(1);
        drop(rx_closed);
        let exited_handle = std::thread::Builder::new()
            .name("test-exited-log-worker".into())
            .spawn(|| {})
            .unwrap();
        let exited_writer = AsyncLogWriter {
            inner: Arc::new(AsyncLogWriterInner {
                tx: Some(tx_closed),
                handle: Mutex::new(Some(exited_handle)),
                dropped_events: AtomicU64::new(0),
                write_errors: Arc::new(AtomicU64::new(0)),
            }),
        };
        assert!(
            exited_writer
                .shutdown_with_timeout(Duration::from_secs(2))
                .await
        );
        assert!(exited_writer.is_stopped());
    }
}
