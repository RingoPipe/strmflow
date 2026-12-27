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
        let deadline = tokio::time::Instant::now().checked_add(timeout);
        let remaining = || match deadline {
            Some(d) => d.saturating_duration_since(tokio::time::Instant::now()),
            None => DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT,
        };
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

    #[tokio::test]
    async fn test_shutdown_duration_max_and_burst_backpressure_with_bounded_line() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        let writer = AsyncLogWriter::spawn(2);

        let oversized_secret = format!("Authorization: Bearer top_secret_{}", "x".repeat(32_768));
        for _ in 0..32 {
            let _ = writer.try_write(LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-05-04".to_string(),
                line: oversized_secret.clone(),
                max_size_bytes: 0,
            });
        }

        // Duration::MAX must not panic on Instant arithmetic and must shut down cleanly.
        assert!(writer.shutdown_with_timeout(Duration::MAX).await);
        assert!(writer.is_stopped());

        let log_file = log_dir.join("strmflow-2026-05-04.log");
        if let Ok(content) = std::fs::read_to_string(&log_file) {
            assert!(!content.contains("top_secret_"));
            for line in content.lines() {
                assert!(line.len() <= crate::logging::redact::MAX_DISK_LOG_LINE_BYTES);
            }
        }
    }
}
