use super::disk::{
    flush_and_drop_log_writer, flush_open_log, write_log_entry_buffered_with_tracker,
    DiskLogErrorTracker, LogWriteEntry, OpenLogFile, DISK_LOG_WARN_INTERVAL,
};
use super::retention::{
    cleanup_expired_logs_in_dir_with_tracker, clear_log_files_in_dir_with_tracker,
};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

pub const LOG_WRITER_CHANNEL_CAPACITY: usize = 2048;
pub const DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) enum LogWriterCommand {
    Write(LogWriteEntry),
    FlushAndClose(oneshot::Sender<()>),
    ClearFiles {
        log_dir: PathBuf,
        ack: oneshot::Sender<usize>,
    },
    CleanupExpired {
        log_dir: PathBuf,
        retention_days: u64,
        now: DateTime<Utc>,
        ack: oneshot::Sender<usize>,
    },
    Shutdown(oneshot::Sender<()>),
}

fn handle_control_command(
    cmd: LogWriterCommand,
    state: &mut Option<OpenLogFile>,
    tracker: &DiskLogErrorTracker,
) -> bool {
    match cmd {
        LogWriterCommand::Write(entry) => {
            write_log_entry_buffered_with_tracker(state, &entry, tracker);
            false
        }
        LogWriterCommand::FlushAndClose(ack) => {
            flush_and_drop_log_writer(state, tracker);
            let _ = ack.send(());
            false
        }
        LogWriterCommand::ClearFiles { log_dir, ack } => {
            flush_and_drop_log_writer(state, tracker);
            let removed = clear_log_files_in_dir_with_tracker(&log_dir, Some(tracker));
            let _ = ack.send(removed);
            false
        }
        LogWriterCommand::CleanupExpired {
            log_dir,
            retention_days,
            now,
            ack,
        } => {
            if state.as_ref().is_some_and(|s| s.log_dir == log_dir) {
                flush_and_drop_log_writer(state, tracker);
            }
            let removed = cleanup_expired_logs_in_dir_with_tracker(
                &log_dir,
                retention_days,
                now,
                Some(tracker),
            );
            let _ = ack.send(removed);
            false
        }
        LogWriterCommand::Shutdown(ack) => {
            flush_and_drop_log_writer(state, tracker);
            let _ = ack.send(());
            true
        }
    }
}

fn run_log_writer_loop(mut rx: mpsc::Receiver<LogWriterCommand>, tracker: DiskLogErrorTracker) {
    let mut state: Option<OpenLogFile> = None;
    while let Some(first) = rx.blocking_recv() {
        match first {
            LogWriterCommand::Write(entry) => {
                write_log_entry_buffered_with_tracker(&mut state, &entry, &tracker);
                let mut drained = 0usize;
                let mut should_shutdown = false;
                while drained < 256 {
                    match rx.try_recv() {
                        Ok(LogWriterCommand::Write(next)) => {
                            write_log_entry_buffered_with_tracker(&mut state, &next, &tracker);
                            drained += 1;
                        }
                        Ok(cmd) => {
                            should_shutdown = handle_control_command(cmd, &mut state, &tracker);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                if should_shutdown {
                    return;
                }
                if let Some(open) = state.as_mut() {
                    flush_open_log(open, &tracker);
                }
            }
            cmd => {
                if handle_control_command(cmd, &mut state, &tracker) {
                    return;
                }
            }
        }
    }
    flush_and_drop_log_writer(&mut state, &tracker);
}

pub(super) struct AsyncLogWriterInner {
    pub(super) tx: Option<mpsc::Sender<LogWriterCommand>>,
    pub(super) handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub(super) dropped_events: AtomicU64,
    pub(super) write_errors: Arc<AtomicU64>,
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
    pub(super) inner: Arc<AsyncLogWriterInner>,
}

impl AsyncLogWriter {
    pub fn spawn(capacity: usize) -> Self {
        let (tx, rx) = mpsc::channel(capacity.max(1));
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

    pub(crate) fn try_write(&self, entry: LogWriteEntry) -> bool {
        let Some(tx) = self.inner.tx.as_ref() else {
            self.inner.dropped_events.fetch_add(1, Ordering::Relaxed);
            crate::metrics::record_log_dropped_event();
            return false;
        };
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

    #[cfg(test)]
    pub(crate) fn is_stopped(&self) -> bool {
        self.inner.handle.lock().is_none()
    }
}
