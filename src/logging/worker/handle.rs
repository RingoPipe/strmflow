use super::super::disk::{DiskLogErrorTracker, LogWriteEntry, DISK_LOG_WARN_INTERVAL};
use super::super::redact::sanitize_disk_log_line;
use super::command::LogWriterCommand;
use super::loop_runner::run_log_writer_loop;
use chrono::Utc;
use parking_lot::Mutex;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const MAX_LOG_WRITER_CHANNEL_CAPACITY: usize = 65_536;

pub(in crate::logging) struct AsyncLogWriterInner {
    pub(in crate::logging) tx: Option<mpsc::Sender<LogWriterCommand>>,
    pub(in crate::logging) handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub(in crate::logging) dropped_events: AtomicU64,
    pub(in crate::logging) write_errors: Arc<AtomicU64>,
}

impl Drop for AsyncLogWriterInner {
    fn drop(&mut self) {
        // Close the command channel before joining so run_log_writer_loop drains
        // pending writes, flushes the open file handle, and exits promptly.
        self.tx.take();
        let Some(handle) = self.handle.lock().take() else {
            return;
        };
        if handle.thread().id() == std::thread::current().id() {
            return;
        }
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            if rt.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                tokio::task::block_in_place(|| {
                    let _ = handle.join();
                });
                return;
            }
        }
        let _ = handle.join();
    }
}

#[derive(Clone)]
pub struct AsyncLogWriter {
    pub(in crate::logging) inner: Arc<AsyncLogWriterInner>,
}

impl AsyncLogWriter {
    pub fn spawn(capacity: usize) -> Self {
        let bounded_capacity = capacity.clamp(1, MAX_LOG_WRITER_CHANNEL_CAPACITY);
        let (tx, rx) = mpsc::channel(bounded_capacity);
        let write_errors = Arc::new(AtomicU64::new(0));
        let tracker = DiskLogErrorTracker::new(Arc::clone(&write_errors), DISK_LOG_WARN_INTERVAL);
        let handle = std::thread::Builder::new()
            .name("strmflow-log-writer".into())
            .spawn(move || run_log_writer_loop(rx, tracker))
            .ok();
        Self {
            inner: Arc::new(AsyncLogWriterInner {
                tx: Some(tx),
                handle: Mutex::new(handle),
                dropped_events: AtomicU64::new(0),
                write_errors,
            }),
        }
    }

    pub(crate) fn try_write(&self, mut entry: LogWriteEntry) -> bool {
        let Some(tx) = self.inner.tx.as_ref() else {
            self.inner.dropped_events.fetch_add(1, Ordering::Relaxed);
            crate::metrics::record_log_dropped_event();
            return false;
        };
        if let Cow::Owned(sanitized) = sanitize_disk_log_line(&entry.line) {
            entry.line = sanitized;
        }
        match tx.try_send(LogWriterCommand::Write(entry)) {
            Ok(()) => true,
            Err(_) => {
                self.inner.dropped_events.fetch_add(1, Ordering::Relaxed);
                crate::metrics::record_log_dropped_event();
                false
            }
        }
    }

    pub fn dropped_count(&self) -> u64 {
        self.inner.dropped_events.load(Ordering::Relaxed)
    }

    pub fn write_error_count(&self) -> u64 {
        self.inner.write_errors.load(Ordering::Relaxed)
    }

    pub async fn flush_and_close(&self) {
        let Some(tx_cmd) = self.inner.tx.as_ref() else {
            return;
        };
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            tx_cmd.send(LogWriterCommand::FlushAndClose(tx)),
        )
        .await
        .is_ok_and(|res| res.is_ok())
        {
            let _ = tokio::time::timeout(Duration::from_secs(5), rx).await;
        }
    }

    pub async fn clear_files(&self, log_dir: PathBuf) -> usize {
        let Some(tx_cmd) = self.inner.tx.as_ref() else {
            return 0;
        };
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            tx_cmd.send(LogWriterCommand::ClearFiles { log_dir, ack: tx }),
        )
        .await
        .is_ok_and(|res| res.is_ok())
        {
            if let Ok(Ok(removed)) = tokio::time::timeout(Duration::from_secs(10), rx).await {
                return removed;
            }
        }
        0
    }

    pub async fn cleanup_expired(&self, log_dir: PathBuf, retention_days: u64) -> usize {
        let Some(tx_cmd) = self.inner.tx.as_ref() else {
            return 0;
        };
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            tx_cmd.send(LogWriterCommand::CleanupExpired {
                log_dir,
                retention_days,
                now: Utc::now(),
                ack: tx,
            }),
        )
        .await
        .is_ok_and(|res| res.is_ok())
        {
            if let Ok(Ok(removed)) = tokio::time::timeout(Duration::from_secs(30), rx).await {
                return removed;
            }
        }
        0
    }

    #[cfg(test)]
    pub(crate) fn is_stopped(&self) -> bool {
        self.inner.handle.lock().is_none()
    }
}
