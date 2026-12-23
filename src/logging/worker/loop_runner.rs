use super::super::disk::{
    flush_and_drop_log_writer, flush_open_log, write_log_entry_buffered_with_tracker,
    DiskLogErrorTracker, OpenLogFile,
};
use super::command::{handle_control_command, LogWriterCommand};
use tokio::sync::mpsc;

const LOG_WRITE_BATCH_LIMIT: usize = 256;

pub(super) fn run_log_writer_loop(
    mut rx: mpsc::Receiver<LogWriterCommand>,
    tracker: DiskLogErrorTracker,
) {
    let mut state: Option<OpenLogFile> = None;
    while let Some(first) = rx.blocking_recv() {
        match first {
            LogWriterCommand::Write(entry) => {
                write_log_entry_buffered_with_tracker(&mut state, &entry, &tracker);
                let mut drained = 0usize;
                let mut should_shutdown = false;
                while drained < LOG_WRITE_BATCH_LIMIT {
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
