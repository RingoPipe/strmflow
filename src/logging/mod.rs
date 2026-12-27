#![warn(clippy::too_many_lines)]

mod bridge;
mod disk;
mod filter;
mod http_trace;
mod redact;
mod retention;
mod worker;

pub use bridge::{
    clear_realtime_log_bridge, is_noisy_third_party_debug_target, map_target_to_scope,
    register_realtime_log_bridge, RealtimeBridgeSink, RealtimeTracingBridgeLayer,
};
pub(crate) use disk::LogWriteEntry;
#[cfg(test)]
use disk::{flush_and_drop_log_writer, open_daily_log_file, DISK_LOG_WARN_INTERVAL};
#[cfg(test)]
pub(crate) use disk::{
    flush_open_log, write_line_to_open_log, write_log_entry_buffered,
    write_log_entry_buffered_with_tracker, DiskLogErrorTracker, OpenLogFile,
};

pub use filter::{
    env_filter_from_log_level, init_tracing, try_env_filter_from_log_level, LogFilterReloader,
    LogFormat,
};

pub use http_trace::{
    build_http_trace_layer, sanitize_request_id, sanitize_request_path, HttpTraceLayer,
    HttpTraceService, ResponseTagService, REQUEST_ID_HEADER,
};

#[cfg(test)]
use retention::parse_log_file_date;
pub use retention::{
    cleanup_expired_logs_in_dir, clear_log_files_in_dir, is_strmflow_log_file,
    should_run_log_retention_cleanup,
};
#[cfg(all(test, unix))]
pub(crate) use retention::{
    cleanup_expired_logs_in_dir_with_tracker, clear_log_files_in_dir_with_tracker,
};

pub use worker::{
    AsyncLogWriter, DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT, LOG_WRITER_CHANNEL_CAPACITY,
};
#[cfg(test)]
use worker::{AsyncLogWriterInner, LogWriterCommand};

#[cfg(test)]
#[path = "../unit_tests/logging.rs"]
#[allow(clippy::too_many_lines)]
mod tests;
