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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::disk::DISK_LOG_WARN_INTERVAL;
    use chrono::TimeZone;
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;

    #[test]
    fn test_cleanup_expired_only_closes_open_writer_for_matching_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("dir_a");
        let dir_b = tmp.path().join("dir_b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::write(dir_b.join("strmflow-2020-01-01.log"), "old\n").unwrap();

        let now = Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap();
        let tracker = DiskLogErrorTracker::new(Arc::new(AtomicU64::new(0)), DISK_LOG_WARN_INTERVAL);
        let mut state: Option<OpenLogFile> = None;

        // Open a writer in dir_a.
        assert!(!handle_control_command(
            LogWriterCommand::Write(LogWriteEntry {
                log_dir: dir_a.clone(),
                date: "2026-05-01".to_string(),
                line: "hello-a".to_string(),
                max_size_bytes: 0,
            }),
            &mut state,
            &tracker,
        ));
        assert!(state.is_some());

        // CleanupExpired on dir_b deletes dir_b's expired log without closing dir_a's open handle.
        let (ack_b_tx, mut ack_b_rx) = oneshot::channel();
        assert!(!handle_control_command(
            LogWriterCommand::CleanupExpired {
                log_dir: dir_b.clone(),
                retention_days: 7,
                now,
                ack: ack_b_tx,
            },
            &mut state,
            &tracker,
        ));
        assert_eq!(ack_b_rx.try_recv().unwrap(), 1);
        assert!(
            state.is_some(),
            "cleanup on a different directory must keep open writer intact"
        );

        // CleanupExpired on dir_a flushes and closes dir_a's open handle.
        let (ack_a_tx, mut ack_a_rx) = oneshot::channel();
        assert!(!handle_control_command(
            LogWriterCommand::CleanupExpired {
                log_dir: dir_a.clone(),
                retention_days: 7,
                now,
                ack: ack_a_tx,
            },
            &mut state,
            &tracker,
        ));
        assert_eq!(ack_a_rx.try_recv().unwrap(), 0);
        assert!(
            state.is_none(),
            "cleanup on the active directory must flush and close the open writer"
        );

        // Shutdown returns true and sends acknowledgment.
        let (sd_tx, mut sd_rx) = oneshot::channel();
        assert!(handle_control_command(
            LogWriterCommand::Shutdown(sd_tx),
            &mut state,
            &tracker,
        ));
        assert!(sd_rx.try_recv().is_ok());
    }
}
