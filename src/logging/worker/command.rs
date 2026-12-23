use super::super::disk::{
    flush_and_drop_log_writer, write_log_entry_buffered_with_tracker, DiskLogErrorTracker,
    LogWriteEntry, OpenLogFile,
};
use super::super::retention::{
    cleanup_expired_logs_in_dir_with_tracker, clear_log_files_in_dir_with_tracker,
};
use chrono::{DateTime, Utc};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::oneshot;

pub const LOG_WRITER_CHANNEL_CAPACITY: usize = 2048;
pub const DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub(in crate::logging) enum LogWriterCommand {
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

pub(super) fn handle_control_command(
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
