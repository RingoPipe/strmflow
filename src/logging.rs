use crate::models::LoggingConfig;
use axum::http::{Request, Response, Uri};
use chrono::{DateTime, Local, NaiveDate, Utc};
use clap::ValueEnum;
use parking_lot::Mutex;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::{mpsc, oneshot};
use tower_http::classify::{ServerErrorsAsFailures, ServerErrorsFailureClass, SharedClassifier};
use tower_http::trace::TraceLayer;
use tracing::Span;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

pub const LOG_WRITER_CHANNEL_CAPACITY: usize = 2048;
pub const DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    Text,
    Json,
}

pub type LogFilterReloader = Arc<dyn Fn(EnvFilter) -> Result<(), String> + Send + Sync>;

fn is_standard_env_filter_level(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "trace" | "debug" | "info" | "warn" | "error" | "off"
    )
}

/// Parses a StrmFlow `LoggingConfig.log_level` (a named level such as `quiet`, `trace`,
/// `debug`, `info`, `warn`, `warning`, `error`, `off`, or valid `EnvFilter` directives with
/// `target=level` entries) into a `tracing_subscriber::EnvFilter`.
pub fn try_env_filter_from_log_level(level: &str) -> Result<EnvFilter, String> {
    let trimmed = level.trim();
    if trimmed.is_empty() {
        return Err("logging.log_level cannot be empty".to_string());
    }
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "quiet" => Some("warn"),
        "trace" => Some("trace"),
        "debug" => Some("debug"),
        "info" => Some("info"),
        "warn" | "warning" => Some("warn"),
        "error" => Some("error"),
        "off" => Some("off"),
        _ => None,
    };
    if let Some(named) = normalized {
        return EnvFilter::try_new(named)
            .map_err(|e| format!("invalid logging.log_level '{}': {}", trimmed, e));
    }

    if !trimmed.contains('=') {
        return Err(format!(
            "invalid logging.log_level '{}': expected one of quiet, trace, debug, info, warn, warning, error, off, or an EnvFilter directive (e.g. strmflow=debug)",
            trimmed
        ));
    }

    for directive in trimmed.split(',') {
        let part = directive.trim();
        if part.is_empty() {
            return Err(format!(
                "invalid logging.log_level '{}': empty directive segment",
                trimmed
            ));
        }
        if let Some((target, value)) = part.split_once('=') {
            if target.trim().is_empty() || value.trim().is_empty() {
                return Err(format!(
                    "invalid logging.log_level '{}': malformed directive '{}'",
                    trimmed, part
                ));
            }
        } else if !is_standard_env_filter_level(part) {
            return Err(format!(
                "invalid logging.log_level '{}': unknown bare directive '{}'",
                trimmed, part
            ));
        }
    }

    EnvFilter::try_new(trimmed)
        .map_err(|e| format!("invalid logging.log_level '{}': {}", trimmed, e))
}

/// Maps a StrmFlow `LoggingConfig.log_level` (e.g. `quiet`, `info`, `debug`, or a full
/// `EnvFilter` directive) to a `tracing_subscriber::EnvFilter`, falling back to `info`
/// if a legacy database row contains an invalid value.
pub fn env_filter_from_log_level(level: &str) -> EnvFilter {
    try_env_filter_from_log_level(level).unwrap_or_else(|_| EnvFilter::new("info"))
}

/// Initializes the global `tracing` subscriber in either plain text or JSON format,
/// returning a type-erased handle that reloads the `EnvFilter` live at runtime.
pub fn init_tracing(format: LogFormat, initial_filter: EnvFilter) -> LogFilterReloader {
    let (filter_layer, reload_handle) = tracing_subscriber::reload::Layer::new(initial_filter);
    let reloader: LogFilterReloader =
        Arc::new(move |new_filter| reload_handle.reload(new_filter).map_err(|e| e.to_string()));

    match format {
        LogFormat::Text => {
            tracing_subscriber::registry()
                .with(filter_layer)
                .with(tracing_subscriber::fmt::layer())
                .init();
        }
        LogFormat::Json => {
            tracing_subscriber::registry()
                .with(filter_layer)
                .with(tracing_subscriber::fmt::layer().json())
                .init();
        }
    }

    reloader
}

/// Returns only the path component of an HTTP URI, stripping any query string so sensitive
/// tokens (`code`, `token`, `api_key`, etc.) are never recorded in trace spans.
pub fn sanitize_request_path(uri: &Uri) -> &str {
    uri.path()
}

pub type HttpTraceLayer<B> = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<B>) -> Span,
    (),
    fn(&Response<axum::body::Body>, Duration, &Span),
    (),
    (),
    fn(ServerErrorsFailureClass, Duration, &Span),
>;

/// Builds the HTTP `TraceLayer` logging method, sanitized path, response status, and latency
/// while never logging raw query strings, authorization headers, cookies, or webhook secrets.
pub fn build_http_trace_layer<B>() -> HttpTraceLayer<B> {
    fn make_span<B>(request: &Request<B>) -> Span {
        let method = request.method();
        let path = sanitize_request_path(request.uri());
        tracing::info_span!(
            "http_request",
            method = %method,
            path = %path,
        )
    }

    fn on_response(response: &Response<axum::body::Body>, latency: Duration, _span: &Span) {
        let status = response.status().as_u16();
        let latency_ms = latency.as_millis() as u64;
        if status >= 500 {
            tracing::error!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else if status >= 400 {
            tracing::warn!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else {
            tracing::info!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        }
    }

    fn on_failure(failure_class: ServerErrorsFailureClass, latency: Duration, _span: &Span) {
        tracing::error!(
            classification = %failure_class,
            latency_ms = latency.as_millis() as u64,
            "http request failed"
        );
    }

    TraceLayer::new_for_http()
        .make_span_with(make_span as fn(&Request<B>) -> Span)
        .on_request(())
        .on_response(on_response as fn(&Response<axum::body::Body>, Duration, &Span))
        .on_body_chunk(())
        .on_eos(())
        .on_failure(on_failure as fn(ServerErrorsFailureClass, Duration, &Span))
}

#[derive(Debug, Clone)]
pub(crate) struct LogWriteEntry {
    pub log_dir: PathBuf,
    pub date: String,
    pub line: String,
    pub max_size_bytes: u64,
}

enum LogWriterCommand {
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

pub(crate) struct OpenLogFile {
    log_dir: PathBuf,
    date: String,
    writer: BufWriter<std::fs::File>,
    current_size: u64,
}

#[cfg(test)]
impl OpenLogFile {
    pub(crate) fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

fn flush_and_drop_log_writer(state: &mut Option<OpenLogFile>) {
    if let Some(mut open) = state.take() {
        let _ = open.writer.flush();
    }
}

fn next_rotation_path(log_dir: &Path, date: &str) -> PathBuf {
    let mut idx = 1u64;
    loop {
        let candidate = log_dir.join(format!("strmflow-{}.{}.log", date, idx));
        if !candidate.exists() {
            return candidate;
        }
        idx = idx.saturating_add(1);
    }
}

fn open_daily_log_file(log_dir: &Path, date: &str) -> Option<OpenLogFile> {
    let clean_dir = crate::filemanager::strip_trailing_separators(log_dir);
    if std::fs::symlink_metadata(&clean_dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        tracing::warn!(
            log_dir = %log_dir.display(),
            "Skipping disk log write because log_dir is a symlink"
        );
        return None;
    }
    if std::fs::create_dir_all(log_dir).is_err() {
        return None;
    }
    let path = log_dir.join(format!("strmflow-{}.log", date));
    if std::fs::symlink_metadata(&path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        tracing::warn!(
            log_path = %path.display(),
            "Skipping disk log write because target log file is a symlink"
        );
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    let current_size = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some(OpenLogFile {
        log_dir: log_dir.to_path_buf(),
        date: date.to_string(),
        writer: BufWriter::new(file),
        current_size,
    })
}

pub(crate) fn write_log_entry_buffered(state: &mut Option<OpenLogFile>, entry: &LogWriteEntry) {
    let needs_open = match state {
        Some(open) => open.log_dir != entry.log_dir || open.date != entry.date,
        None => true,
    };
    if needs_open {
        flush_and_drop_log_writer(state);
        *state = open_daily_log_file(&entry.log_dir, &entry.date);
    }

    let incoming_bytes = entry.line.len() as u64 + 1;
    let should_rotate = match state {
        Some(open) => {
            entry.max_size_bytes > 0
                && open.current_size > 0
                && open.current_size.saturating_add(incoming_bytes) > entry.max_size_bytes
        }
        None => false,
    };

    if should_rotate {
        flush_and_drop_log_writer(state);
        let active_path = entry.log_dir.join(format!("strmflow-{}.log", entry.date));
        if active_path.exists() {
            let rotated_path = next_rotation_path(&entry.log_dir, &entry.date);
            let _ = std::fs::rename(&active_path, &rotated_path);
        }
        *state = open_daily_log_file(&entry.log_dir, &entry.date);
    }

    if let Some(open) = state.as_mut() {
        if writeln!(open.writer, "{}", entry.line).is_ok() {
            open.current_size = open.current_size.saturating_add(incoming_bytes);
        }
    }
}

/// Returns `true` iff `file_name` matches `strmflow-*.log`.
pub fn is_strmflow_log_file(file_name: &str) -> bool {
    file_name.starts_with("strmflow-") && file_name.ends_with(".log")
}

fn parse_log_file_date(file_name: &str) -> Option<NaiveDate> {
    let rest = file_name.strip_prefix("strmflow-")?;
    let date_prefix = rest.get(..10)?;
    NaiveDate::parse_from_str(date_prefix, "%Y-%m-%d").ok()
}

/// Deletes all regular non-symlink `strmflow-*.log` files in `log_dir`.
pub fn clear_log_files_in_dir(log_dir: &Path) -> usize {
    let mut removed = 0usize;
    let clean_dir = crate::filemanager::strip_trailing_separators(log_dir);
    let Ok(dir_meta) = std::fs::symlink_metadata(&clean_dir) else {
        return 0;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return 0;
    }
    if let Ok(rd) = std::fs::read_dir(log_dir) {
        for entry in rd.flatten() {
            let is_regular_file = entry
                .file_type()
                .map(|ft| ft.is_file() && !ft.is_symlink())
                .unwrap_or(false);
            if !is_regular_file {
                continue;
            }
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if is_strmflow_log_file(name_str) && std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Deletes only regular non-symlink `strmflow-*.log` files in `log_dir` older than `retention_days` relative to `now`.
pub fn cleanup_expired_logs_in_dir(
    log_dir: &Path,
    retention_days: u64,
    now: DateTime<Utc>,
) -> usize {
    let mut removed = 0usize;
    let clean_dir = crate::filemanager::strip_trailing_separators(log_dir);
    let Ok(dir_meta) = std::fs::symlink_metadata(&clean_dir) else {
        return 0;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return 0;
    }
    let today = now.date_naive();
    let retention_days_i64 = i64::try_from(retention_days).unwrap_or(i64::MAX);
    let cutoff_sys: Option<SystemTime> = SystemTime::from(now)
        .checked_sub(Duration::from_secs(retention_days.saturating_mul(86400)));

    if let Ok(rd) = std::fs::read_dir(log_dir) {
        for entry in rd.flatten() {
            let is_regular_file = entry
                .file_type()
                .map(|ft| ft.is_file() && !ft.is_symlink())
                .unwrap_or(false);
            if !is_regular_file {
                continue;
            }
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !is_strmflow_log_file(name_str) {
                continue;
            }

            let expired = if let Some(file_date) = parse_log_file_date(name_str) {
                (today - file_date).num_days() > retention_days_i64
            } else if let Some(cutoff) = cutoff_sys {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .map(|mtime| mtime < cutoff)
                    .unwrap_or(false)
            } else {
                false
            };

            if expired && std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Evaluates whether the scheduled log retention cleanup should run at `now_local`,
/// deduplicating execution to at most once per local minute.
pub fn should_run_log_retention_cleanup(
    cfg: &LoggingConfig,
    now_local: &DateTime<Local>,
    last_minute: &mut Option<String>,
) -> bool {
    if !cfg.cleanup_enabled {
        return false;
    }
    let expr = cfg.cleanup_cron.trim();
    if expr.is_empty() {
        return false;
    }
    let minute_key = now_local.format("%Y-%m-%d %H:%M").to_string();
    if last_minute.as_deref() == Some(minute_key.as_str()) {
        return false;
    }
    if crate::cron_expr::cron_matches_local(expr, now_local).unwrap_or(false) {
        *last_minute = Some(minute_key);
        true
    } else {
        false
    }
}

fn run_log_writer_loop(mut rx: mpsc::Receiver<LogWriterCommand>) {
    let mut state: Option<OpenLogFile> = None;
    while let Some(first) = rx.blocking_recv() {
        match first {
            LogWriterCommand::Write(entry) => {
                write_log_entry_buffered(&mut state, &entry);
                let mut drained = 0usize;
                let mut should_shutdown = false;
                while drained < 256 {
                    match rx.try_recv() {
                        Ok(LogWriterCommand::Write(next)) => {
                            write_log_entry_buffered(&mut state, &next);
                            drained += 1;
                        }
                        Ok(LogWriterCommand::FlushAndClose(ack)) => {
                            flush_and_drop_log_writer(&mut state);
                            let _ = ack.send(());
                            break;
                        }
                        Ok(LogWriterCommand::ClearFiles { log_dir, ack }) => {
                            flush_and_drop_log_writer(&mut state);
                            let removed = clear_log_files_in_dir(&log_dir);
                            let _ = ack.send(removed);
                            break;
                        }
                        Ok(LogWriterCommand::CleanupExpired {
                            log_dir,
                            retention_days,
                            now,
                            ack,
                        }) => {
                            if state.as_ref().is_some_and(|s| s.log_dir == log_dir) {
                                flush_and_drop_log_writer(&mut state);
                            }
                            let removed =
                                cleanup_expired_logs_in_dir(&log_dir, retention_days, now);
                            let _ = ack.send(removed);
                            break;
                        }
                        Ok(LogWriterCommand::Shutdown(ack)) => {
                            flush_and_drop_log_writer(&mut state);
                            let _ = ack.send(());
                            should_shutdown = true;
                            break;
                        }
                        Err(_) => break,
                    }
                }
                if should_shutdown {
                    return;
                }
                if let Some(open) = state.as_mut() {
                    let _ = open.writer.flush();
                }
            }
            LogWriterCommand::FlushAndClose(ack) => {
                flush_and_drop_log_writer(&mut state);
                let _ = ack.send(());
            }
            LogWriterCommand::ClearFiles { log_dir, ack } => {
                flush_and_drop_log_writer(&mut state);
                let removed = clear_log_files_in_dir(&log_dir);
                let _ = ack.send(removed);
            }
            LogWriterCommand::CleanupExpired {
                log_dir,
                retention_days,
                now,
                ack,
            } => {
                if state.as_ref().is_some_and(|s| s.log_dir == log_dir) {
                    flush_and_drop_log_writer(&mut state);
                }
                let removed = cleanup_expired_logs_in_dir(&log_dir, retention_days, now);
                let _ = ack.send(removed);
            }
            LogWriterCommand::Shutdown(ack) => {
                flush_and_drop_log_writer(&mut state);
                let _ = ack.send(());
                return;
            }
        }
    }
    flush_and_drop_log_writer(&mut state);
}

#[derive(Clone)]
pub struct AsyncLogWriter {
    tx: mpsc::Sender<LogWriterCommand>,
    handle: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
    dropped_events: Arc<AtomicU64>,
}

impl AsyncLogWriter {
    pub fn spawn(capacity: usize) -> Self {
        let (tx, rx) = mpsc::channel(capacity.max(1));
        let handle = std::thread::Builder::new()
            .name("strmflow-log-writer".into())
            .spawn(move || run_log_writer_loop(rx))
            .ok();
        Self {
            tx,
            handle: Arc::new(Mutex::new(handle)),
            dropped_events: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(crate) fn try_write(&self, entry: LogWriteEntry) -> bool {
        match self.tx.try_send(LogWriterCommand::Write(entry)) {
            Ok(()) => true,
            Err(_) => {
                self.dropped_events.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped_events.load(Ordering::Relaxed)
    }

    pub async fn flush_and_close(&self) {
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            self.tx.send(LogWriterCommand::FlushAndClose(tx)),
        )
        .await
        .is_ok_and(|res| res.is_ok())
        {
            let _ = tokio::time::timeout(Duration::from_secs(5), rx).await;
        }
    }

    pub async fn clear_files(&self, log_dir: PathBuf) -> usize {
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            self.tx
                .send(LogWriterCommand::ClearFiles { log_dir, ack: tx }),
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
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            self.tx.send(LogWriterCommand::CleanupExpired {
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

        let (tx, rx) = oneshot::channel();
        match tokio::time::timeout(remaining(), self.tx.send(LogWriterCommand::Shutdown(tx))).await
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

        let handle = self.handle.lock().take();
        if let Some(handle) = handle {
            let join_budget = remaining();
            if join_budget.is_zero() {
                tracing::warn!(
                    "AsyncLogWriter shutdown budget ({:?}) exhausted before joining worker thread; detaching stalled worker thread",
                    timeout
                );
                return false;
            }
            let join_task = tokio::task::spawn_blocking(move || {
                let _ = handle.join();
            });
            match tokio::time::timeout(join_budget, join_task).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::warn!("AsyncLogWriter worker thread join task failed: {}", err);
                    return false;
                }
                Err(_) => {
                    tracing::warn!(
                        "Timed out joining AsyncLogWriter worker thread after {:?}; detaching stalled worker thread",
                        timeout
                    );
                    return false;
                }
            }
        }

        !timed_out
    }

    #[cfg(test)]
    pub(crate) fn is_stopped(&self) -> bool {
        self.handle.lock().is_none()
    }
}

#[cfg(test)]
#[path = "unit_tests/logging.rs"]
mod tests;

#[cfg(test)]
mod log_level_tests {
    use super::*;

    #[test]
    fn test_try_env_filter_from_log_level_accepts_named_levels_and_directives() {
        assert_eq!(
            try_env_filter_from_log_level("quiet").unwrap().to_string(),
            "warn"
        );
        assert_eq!(
            try_env_filter_from_log_level(" QUIET ")
                .unwrap()
                .to_string(),
            "warn"
        );
        assert_eq!(
            try_env_filter_from_log_level("trace").unwrap().to_string(),
            "trace"
        );
        assert_eq!(
            try_env_filter_from_log_level("debug").unwrap().to_string(),
            "debug"
        );
        assert_eq!(
            try_env_filter_from_log_level("info").unwrap().to_string(),
            "info"
        );
        assert_eq!(
            try_env_filter_from_log_level("warn").unwrap().to_string(),
            "warn"
        );
        assert_eq!(
            try_env_filter_from_log_level("WARNING")
                .unwrap()
                .to_string(),
            "warn"
        );
        assert_eq!(
            try_env_filter_from_log_level("error").unwrap().to_string(),
            "error"
        );
        assert_eq!(
            try_env_filter_from_log_level("off").unwrap().to_string(),
            "off"
        );

        let multi = try_env_filter_from_log_level("strmflow=debug,tower_http=warn")
            .unwrap()
            .to_string();
        assert!(multi.contains("strmflow=debug"), "got {}", multi);
        assert!(multi.contains("tower_http=warn"), "got {}", multi);

        let mixed = try_env_filter_from_log_level("info,strmflow=debug")
            .unwrap()
            .to_string();
        assert!(mixed.contains("info"), "got {}", mixed);
        assert!(mixed.contains("strmflow=debug"), "got {}", mixed);
    }

    #[test]
    fn test_try_env_filter_from_log_level_rejects_empty_bare_and_malformed_values() {
        for invalid in [
            "",
            "   ",
            "verbose",
            "invalid_level",
            "[[[invalid",
            "strmflow=notalevel",
            "strmflow=",
            "=debug",
            "strmflow=debug,",
            ",strmflow=debug",
            "strmflow=debug,unknown_bare",
        ] {
            assert!(
                try_env_filter_from_log_level(invalid).is_err(),
                "expected '{}' to be rejected",
                invalid
            );
            assert_eq!(
                env_filter_from_log_level(invalid).to_string(),
                "info",
                "legacy fallback for '{}' should be info",
                invalid
            );
        }
    }
}
