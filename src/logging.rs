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

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    Text,
    Json,
}

pub type LogFilterReloader = Arc<dyn Fn(EnvFilter) -> Result<(), String> + Send + Sync>;

/// Maps a StrmFlow `LoggingConfig.log_level` (e.g. `quiet`, `info`, `debug`, or a full
/// `EnvFilter` directive) to a `tracing_subscriber::EnvFilter`.
pub fn env_filter_from_log_level(level: &str) -> EnvFilter {
    let trimmed = level.trim();
    if trimmed.is_empty() {
        return EnvFilter::new("info");
    }
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "quiet" => "warn",
        "trace" => "trace",
        "debug" => "debug",
        "info" => "info",
        "warn" | "warning" => "warn",
        "error" => "error",
        "off" => "off",
        _ => trimmed,
    };
    EnvFilter::try_new(normalized).unwrap_or_else(|_| EnvFilter::new("info"))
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
        let (tx, rx) = oneshot::channel();
        if tokio::time::timeout(
            Duration::from_secs(5),
            self.tx.send(LogWriterCommand::Shutdown(tx)),
        )
        .await
        .is_ok_and(|res| res.is_ok())
        {
            let _ = tokio::time::timeout(Duration::from_secs(5), rx).await;
        }
        let handle = self.handle.lock().take();
        if let Some(handle) = handle {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = handle.join();
            })
            .await;
        }
    }

    #[cfg(test)]
    pub(crate) fn is_stopped(&self) -> bool {
        self.handle.lock().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, Router};
    use chrono::TimeZone;
    use tower::ServiceExt;

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBuf {
        type Writer = SharedBuf;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn test_size_based_rotation_creates_indexed_files() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        let mut state: Option<OpenLogFile> = None;

        // Limit each file to 40 bytes so each 25-byte line forces rotation on the next write.
        for i in 1..=5 {
            write_log_entry_buffered(
                &mut state,
                &LogWriteEntry {
                    log_dir: log_dir.clone(),
                    date: "2026-03-15".to_string(),
                    line: format!("log-entry-number-{:02}-payload", i),
                    max_size_bytes: 40,
                },
            );
        }
        flush_and_drop_log_writer(&mut state);

        let active = log_dir.join("strmflow-2026-03-15.log");
        let r1 = log_dir.join("strmflow-2026-03-15.1.log");
        let r2 = log_dir.join("strmflow-2026-03-15.2.log");
        let r3 = log_dir.join("strmflow-2026-03-15.3.log");
        let r4 = log_dir.join("strmflow-2026-03-15.4.log");

        assert!(active.exists(), "active log file should exist");
        assert!(r1.exists(), "first rotated file .1.log should exist");
        assert!(r2.exists(), "second rotated file .2.log should exist");
        assert!(r3.exists(), "third rotated file .3.log should exist");
        assert!(r4.exists(), "fourth rotated file .4.log should exist");

        assert!(std::fs::read_to_string(&r1)
            .unwrap()
            .contains("log-entry-number-01"));
        assert!(std::fs::read_to_string(&r2)
            .unwrap()
            .contains("log-entry-number-02"));
        assert!(std::fs::read_to_string(&active)
            .unwrap()
            .contains("log-entry-number-05"));
    }

    #[test]
    fn test_retention_cleanup_deletes_only_expired_strmflow_logs() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();

        let now = Utc.with_ymd_and_hms(2026, 3, 20, 3, 0, 0).unwrap();

        // Expired logs (older than 7 days: before 2026-03-13)
        let old_daily = log_dir.join("strmflow-2026-03-10.log");
        let old_rotated = log_dir.join("strmflow-2026-03-12.1.log");
        // Recent logs (within 7 days)
        let boundary_day = log_dir.join("strmflow-2026-03-13.log");
        let recent_daily = log_dir.join("strmflow-2026-03-19.log");
        let today_daily = log_dir.join("strmflow-2026-03-20.log");
        // Unrelated files that MUST NOT be deleted
        let unrelated_txt = log_dir.join("notes.txt");
        let unrelated_log = log_dir.join("other-2020-01-01.log");
        let nested_dir = log_dir.join("strmflow-2020-01-01.log-dir");

        for p in [
            &old_daily,
            &old_rotated,
            &boundary_day,
            &recent_daily,
            &today_daily,
            &unrelated_txt,
            &unrelated_log,
        ] {
            let mut f = std::fs::File::create(p).unwrap();
            writeln!(f, "sample").unwrap();
        }
        std::fs::create_dir_all(&nested_dir).unwrap();

        let removed = cleanup_expired_logs_in_dir(&log_dir, 7, now);
        assert_eq!(removed, 2);

        assert!(!old_daily.exists());
        assert!(!old_rotated.exists());
        assert!(boundary_day.exists());
        assert!(recent_daily.exists());
        assert!(today_daily.exists());
        assert!(unrelated_txt.exists());
        assert!(unrelated_log.exists());
        assert!(nested_dir.exists());
    }

    #[test]
    fn test_parse_log_file_date_and_cleanup_handle_multibyte_utf8_filenames() {
        // Byte index 10 falls inside a 3-byte UTF-8 character in "中文测试日志.log".
        assert_eq!(parse_log_file_date("strmflow-中文测试日志.log"), None);
        assert_eq!(
            parse_log_file_date("strmflow-2026-03-10.log"),
            NaiveDate::from_ymd_opt(2026, 3, 10)
        );

        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();

        let utf8_log = log_dir.join("strmflow-中文测试日志.log");
        let mut f = std::fs::File::create(&utf8_log).unwrap();
        writeln!(f, "sample").unwrap();

        // Must not panic when scanning log_dir containing multibyte UTF-8 strmflow-*.log files.
        let now = Utc::now();
        let removed = cleanup_expired_logs_in_dir(&log_dir, 7, now);
        assert_eq!(removed, 0);
        assert!(utf8_log.exists());
    }

    #[test]
    fn test_should_run_log_retention_cleanup_matches_and_dedups_minute() {
        let mut cfg = LoggingConfig {
            cleanup_enabled: true,
            cleanup_cron: "30 3 * * *".to_string(),
            ..Default::default()
        };

        let dt_match = Local.with_ymd_and_hms(2026, 3, 20, 3, 30, 10).unwrap();
        let dt_same_min = Local.with_ymd_and_hms(2026, 3, 20, 3, 30, 45).unwrap();
        let dt_other = Local.with_ymd_and_hms(2026, 3, 20, 3, 31, 0).unwrap();

        let mut last_min = None;
        assert!(should_run_log_retention_cleanup(
            &cfg,
            &dt_match,
            &mut last_min
        ));
        assert!(
            !should_run_log_retention_cleanup(&cfg, &dt_same_min, &mut last_min),
            "must not fire twice in the same local minute"
        );
        assert!(!should_run_log_retention_cleanup(
            &cfg,
            &dt_other,
            &mut last_min
        ));

        cfg.cleanup_enabled = false;
        let mut last_min_disabled = None;
        assert!(!should_run_log_retention_cleanup(
            &cfg,
            &dt_match,
            &mut last_min_disabled
        ));
    }

    #[test]
    fn test_dropped_events_counter_increments_when_channel_full() {
        let (tx, _rx) = mpsc::channel(1);
        let writer = AsyncLogWriter {
            tx,
            handle: Arc::new(Mutex::new(None)),
            dropped_events: Arc::new(AtomicU64::new(0)),
        };

        let entry = LogWriteEntry {
            log_dir: PathBuf::from("/tmp"),
            date: "2026-03-20".to_string(),
            line: "hello".to_string(),
            max_size_bytes: 0,
        };
        assert!(writer.try_write(entry.clone()));
        assert_eq!(writer.dropped_count(), 0);
        assert!(!writer.try_write(entry));
        assert_eq!(writer.dropped_count(), 1);
    }

    #[tokio::test]
    async fn test_http_trace_layer_emits_json_and_redacts_secrets() {
        let buf = SharedBuf::default();
        let subscriber = tracing_subscriber::registry()
            .with(EnvFilter::new("info"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );

        let app = Router::new()
            .route("/api/test", get(|| async { "ok" }))
            .route("/gd-webhook", get(|| async { "ok" }))
            .layer(build_http_trace_layer());

        let _guard = tracing::subscriber::set_default(subscriber);

        let req = axum::http::Request::builder()
            .method("GET")
            .uri("/api/test?token=super_secret_query&code=oauth_secret_code")
            .header("authorization", "Bearer super_secret_bearer")
            .header("cookie", "session=super_secret_cookie")
            .header("x-goog-channel-token", "secret_webhook_token")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let output = String::from_utf8(buf.0.lock().clone()).unwrap();
        assert!(
            !output.contains("super_secret_query"),
            "query token leaked in trace output: {}",
            output
        );
        assert!(
            !output.contains("oauth_secret_code"),
            "oauth code leaked in trace output: {}",
            output
        );
        assert!(
            !output.contains("super_secret_bearer"),
            "authorization header leaked in trace output: {}",
            output
        );
        assert!(
            !output.contains("super_secret_cookie"),
            "cookie header leaked in trace output: {}",
            output
        );
        assert!(
            !output.contains("secret_webhook_token"),
            "webhook token leaked in trace output: {}",
            output
        );

        let lines: Vec<serde_json::Value> = output
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("trace line must be valid JSON"))
            .collect();
        assert!(!lines.is_empty(), "expected at least one JSON trace line");
        let last = lines.last().unwrap();
        assert!(last.get("timestamp").is_some());
        assert_eq!(last["level"].as_str(), Some("INFO"));
        assert!(last.get("target").is_some());
        assert_eq!(last["fields"]["status"].as_u64(), Some(200));
        assert!(last["fields"]["latency_ms"].as_u64().is_some());
        assert_eq!(last["span"]["method"].as_str(), Some("GET"));
        assert_eq!(last["span"]["path"].as_str(), Some("/api/test"));
    }
}
