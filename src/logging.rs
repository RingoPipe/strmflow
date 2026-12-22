use crate::models::LoggingConfig;
use axum::http::{header::HeaderName, HeaderMap, HeaderValue, Request, Response, Uri};
use chrono::{DateTime, Local, NaiveDate, Utc};
use clap::ValueEnum;
use parking_lot::Mutex;
use std::future::Future;
use std::io::{BufWriter, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc, oneshot};
use tower::{Layer, Service};
use tower_http::classify::{ServerErrorsAsFailures, SharedClassifier};
use tower_http::trace::{Trace, TraceLayer};
use tracing::Span;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

pub const LOG_WRITER_CHANNEL_CAPACITY: usize = 2048;
pub const DEFAULT_LOG_WRITER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");
const MAX_REQUEST_ID_LEN: usize = 128;
const DISK_LOG_WARN_INTERVAL: Duration = Duration::from_secs(30);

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

/// Validates an inbound `X-Request-Id` header value to prevent log and header injection.
pub fn sanitize_request_id(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_REQUEST_ID_LEN {
        return None;
    }
    if raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        Some(raw.to_string())
    } else {
        None
    }
}

fn resolve_request_id(headers: &HeaderMap) -> String {
    headers
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(sanitize_request_id)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
}

#[derive(Clone, Debug)]
struct RequestIdExt(String);

#[derive(Clone, Copy, Debug)]
struct HealthProbeResponse;

fn is_health_probe_path(path: &str) -> bool {
    matches!(path, "/healthz" | "/readyz" | "/metrics")
}

type InnerTraceLayer<B> = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<B>) -> Span,
    (),
    fn(&Response<axum::body::Body>, Duration, &Span),
    (),
    (),
    (),
>;

pub struct HttpTraceLayer<B> {
    trace: InnerTraceLayer<B>,
    _marker: PhantomData<fn(B)>,
}

impl<B> Clone for HttpTraceLayer<B> {
    fn clone(&self) -> Self {
        Self {
            trace: self.trace.clone(),
            _marker: PhantomData,
        }
    }
}

#[derive(Clone)]
pub struct ResponseTagService<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for ResponseTagService<S>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
{
    type Response = Response<axum::body::Body>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let is_probe = is_health_probe_path(sanitize_request_path(req.uri()));
        let request_id = req.extensions().get::<RequestIdExt>().cloned();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let mut resp = fut.await?;
            if is_probe {
                resp.extensions_mut().insert(HealthProbeResponse);
            }
            if let Some(RequestIdExt(id)) = request_id {
                if let Ok(header_val) = HeaderValue::from_str(&id) {
                    resp.headers_mut().insert(REQUEST_ID_HEADER, header_val);
                }
            }
            Ok(resp)
        })
    }
}

type InnerTraceService<S, B> = Trace<
    ResponseTagService<S>,
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<B>) -> Span,
    (),
    fn(&Response<axum::body::Body>, Duration, &Span),
    (),
    (),
    (),
>;

pub struct HttpTraceService<S, B> {
    inner: InnerTraceService<S, B>,
}

impl<S: Clone, B> Clone for HttpTraceService<S, B> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<S, B> Layer<S> for HttpTraceLayer<B>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
{
    type Service = HttpTraceService<S, B>;

    fn layer(&self, inner: S) -> Self::Service {
        HttpTraceService {
            inner: self.trace.layer(ResponseTagService { inner }),
        }
    }
}

impl<S, B> Service<Request<B>> for HttpTraceService<S, B>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
    S::Error: std::fmt::Display + 'static,
    B: axum::body::HttpBody + 'static,
{
    type Response = <InnerTraceService<S, B> as Service<Request<B>>>::Response;
    type Error = S::Error;
    type Future = <InnerTraceService<S, B> as Service<Request<B>>>::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<B>) -> Self::Future {
        let request_id = resolve_request_id(req.headers());
        req.extensions_mut().insert(RequestIdExt(request_id));
        self.inner.call(req)
    }
}

/// Builds the HTTP `TraceLayer` logging method, sanitized path, request ID, response status,
/// and latency while echoing `X-Request-Id` and never logging raw query strings, authorization
/// headers, cookies, or webhook secrets.
pub fn build_http_trace_layer<B>() -> HttpTraceLayer<B> {
    fn make_span<B>(request: &Request<B>) -> Span {
        let method = request.method();
        let path = sanitize_request_path(request.uri());
        let request_id = request
            .extensions()
            .get::<RequestIdExt>()
            .map(|r| r.0.as_str())
            .unwrap_or("-");
        tracing::info_span!(
            "http_request",
            method = %method,
            path = %path,
            request_id = %request_id,
        )
    }

    fn on_response(response: &Response<axum::body::Body>, latency: Duration, _span: &Span) {
        let status = response.status().as_u16();
        let latency_ms = latency.as_millis() as u64;
        let is_probe = response.extensions().get::<HealthProbeResponse>().is_some();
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
        } else if is_probe {
            tracing::debug!(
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

    // on_response is the single emitter for all HTTP responses; disable on_failure to prevent duplicate 5xx ERROR logs.
    let trace = TraceLayer::new_for_http()
        .make_span_with(make_span as fn(&Request<B>) -> Span)
        .on_request(())
        .on_response(on_response as fn(&Response<axum::body::Body>, Duration, &Span))
        .on_body_chunk(())
        .on_eos(())
        .on_failure(());

    HttpTraceLayer {
        trace,
        _marker: PhantomData,
    }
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

pub(crate) struct DiskLogErrorTracker {
    write_errors: Arc<AtomicU64>,
    last_warn_at: Mutex<Option<Instant>>,
    suppressed_since_last_warn: AtomicU64,
    warn_interval: Duration,
}

impl DiskLogErrorTracker {
    pub(crate) fn new(write_errors: Arc<AtomicU64>, warn_interval: Duration) -> Self {
        Self {
            write_errors,
            last_warn_at: Mutex::new(None),
            suppressed_since_last_warn: AtomicU64::new(0),
            warn_interval,
        }
    }

    pub(crate) fn record_error(&self, operation: &'static str, path: &Path, err: &std::io::Error) {
        let total_errors = self.write_errors.fetch_add(1, Ordering::Relaxed) + 1;
        crate::metrics::record_log_write_error();
        let now = Instant::now();
        let mut last_warn = self.last_warn_at.lock();
        let should_warn = match *last_warn {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= self.warn_interval,
        };
        if should_warn {
            let suppressed = self.suppressed_since_last_warn.swap(0, Ordering::Relaxed);
            *last_warn = Some(now);
            drop(last_warn);
            // Emit directly to tracing (stdout/stderr), never back into SyncCoordinator::emit_log.
            tracing::warn!(
                operation = operation,
                path = %path.display(),
                error = %err,
                write_errors = total_errors,
                suppressed_warnings = suppressed,
                "Disk log I/O failure"
            );
        } else {
            self.suppressed_since_last_warn
                .fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(crate) struct OpenLogFile<W: Write = std::fs::File> {
    log_dir: PathBuf,
    date: String,
    writer: BufWriter<W>,
    current_size: u64,
}

impl<W: Write> OpenLogFile<W> {
    fn active_path(&self) -> PathBuf {
        self.log_dir.join(format!("strmflow-{}.log", self.date))
    }
}

#[cfg(test)]
impl<W: Write> OpenLogFile<W> {
    pub(crate) fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

pub(crate) fn flush_open_log<W: Write>(open: &mut OpenLogFile<W>, tracker: &DiskLogErrorTracker) {
    if let Err(err) = open.writer.flush() {
        let path = open.active_path();
        tracker.record_error("flush", &path, &err);
    }
}

pub(crate) fn write_line_to_open_log<W: Write>(
    open: &mut OpenLogFile<W>,
    line: &str,
    incoming_bytes: u64,
    tracker: &DiskLogErrorTracker,
) {
    match writeln!(open.writer, "{}", line) {
        Ok(()) => {
            open.current_size = open.current_size.saturating_add(incoming_bytes);
        }
        Err(err) => {
            let path = open.active_path();
            tracker.record_error("write", &path, &err);
        }
    }
}

fn flush_and_drop_log_writer<W: Write>(
    state: &mut Option<OpenLogFile<W>>,
    tracker: &DiskLogErrorTracker,
) {
    if let Some(mut open) = state.take() {
        flush_open_log(&mut open, tracker);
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

fn open_daily_log_file(
    log_dir: &Path,
    date: &str,
    tracker: &DiskLogErrorTracker,
) -> Option<OpenLogFile> {
    let clean_dir = crate::filemanager::strip_trailing_separators(log_dir);
    if std::fs::symlink_metadata(&clean_dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let err = std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because log_dir is a symlink",
        );
        tracker.record_error("open_symlink_dir", log_dir, &err);
        return None;
    }
    if let Err(err) = std::fs::create_dir_all(log_dir) {
        tracker.record_error("create_dir_all", log_dir, &err);
        return None;
    }
    let path = log_dir.join(format!("strmflow-{}.log", date));
    if std::fs::symlink_metadata(&path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let err = std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because target log file is a symlink",
        );
        tracker.record_error("open_symlink_file", &path, &err);
        return None;
    }
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(err) => {
            tracker.record_error("open", &path, &err);
            return None;
        }
    };
    let current_size = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some(OpenLogFile {
        log_dir: log_dir.to_path_buf(),
        date: date.to_string(),
        writer: BufWriter::new(file),
        current_size,
    })
}

#[cfg(test)]
pub(crate) fn write_log_entry_buffered(state: &mut Option<OpenLogFile>, entry: &LogWriteEntry) {
    let tracker = DiskLogErrorTracker::new(Arc::new(AtomicU64::new(0)), DISK_LOG_WARN_INTERVAL);
    write_log_entry_buffered_with_tracker(state, entry, &tracker);
}

pub(crate) fn write_log_entry_buffered_with_tracker(
    state: &mut Option<OpenLogFile>,
    entry: &LogWriteEntry,
    tracker: &DiskLogErrorTracker,
) {
    let needs_open = match state {
        Some(open) => open.log_dir != entry.log_dir || open.date != entry.date,
        None => true,
    };
    if needs_open {
        flush_and_drop_log_writer(state, tracker);
        *state = open_daily_log_file(&entry.log_dir, &entry.date, tracker);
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
        flush_and_drop_log_writer(state, tracker);
        let active_path = entry.log_dir.join(format!("strmflow-{}.log", entry.date));
        if active_path.exists() {
            let rotated_path = next_rotation_path(&entry.log_dir, &entry.date);
            if let Err(err) = std::fs::rename(&active_path, &rotated_path) {
                tracker.record_error("rename", &active_path, &err);
            }
        }
        *state = open_daily_log_file(&entry.log_dir, &entry.date, tracker);
    }

    if let Some(open) = state.as_mut() {
        write_line_to_open_log(open, &entry.line, incoming_bytes, tracker);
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

fn remove_log_file_with_tracker(path: &Path, tracker: Option<&DiskLogErrorTracker>) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(err) => {
            if let Some(tracker) = tracker {
                tracker.record_error("remove_file", path, &err);
            } else {
                tracing::warn!(
                    operation = "remove_file",
                    path = %path.display(),
                    error = %err,
                    "Failed to remove disk log file"
                );
            }
            false
        }
    }
}

/// Deletes all regular non-symlink `strmflow-*.log` files in `log_dir`.
pub fn clear_log_files_in_dir(log_dir: &Path) -> usize {
    clear_log_files_in_dir_with_tracker(log_dir, None)
}

pub(crate) fn clear_log_files_in_dir_with_tracker(
    log_dir: &Path,
    tracker: Option<&DiskLogErrorTracker>,
) -> usize {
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
            if is_strmflow_log_file(name_str)
                && remove_log_file_with_tracker(&entry.path(), tracker)
            {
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
    cleanup_expired_logs_in_dir_with_tracker(log_dir, retention_days, now, None)
}

pub(crate) fn cleanup_expired_logs_in_dir_with_tracker(
    log_dir: &Path,
    retention_days: u64,
    now: DateTime<Utc>,
    tracker: Option<&DiskLogErrorTracker>,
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

            if expired && remove_log_file_with_tracker(&entry.path(), tracker) {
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
                        Ok(LogWriterCommand::FlushAndClose(ack)) => {
                            flush_and_drop_log_writer(&mut state, &tracker);
                            let _ = ack.send(());
                            break;
                        }
                        Ok(LogWriterCommand::ClearFiles { log_dir, ack }) => {
                            flush_and_drop_log_writer(&mut state, &tracker);
                            let removed =
                                clear_log_files_in_dir_with_tracker(&log_dir, Some(&tracker));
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
                                flush_and_drop_log_writer(&mut state, &tracker);
                            }
                            let removed = cleanup_expired_logs_in_dir_with_tracker(
                                &log_dir,
                                retention_days,
                                now,
                                Some(&tracker),
                            );
                            let _ = ack.send(removed);
                            break;
                        }
                        Ok(LogWriterCommand::Shutdown(ack)) => {
                            flush_and_drop_log_writer(&mut state, &tracker);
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
                    flush_open_log(open, &tracker);
                }
            }
            LogWriterCommand::FlushAndClose(ack) => {
                flush_and_drop_log_writer(&mut state, &tracker);
                let _ = ack.send(());
            }
            LogWriterCommand::ClearFiles { log_dir, ack } => {
                flush_and_drop_log_writer(&mut state, &tracker);
                let removed = clear_log_files_in_dir_with_tracker(&log_dir, Some(&tracker));
                let _ = ack.send(removed);
            }
            LogWriterCommand::CleanupExpired {
                log_dir,
                retention_days,
                now,
                ack,
            } => {
                if state.as_ref().is_some_and(|s| s.log_dir == log_dir) {
                    flush_and_drop_log_writer(&mut state, &tracker);
                }
                let removed = cleanup_expired_logs_in_dir_with_tracker(
                    &log_dir,
                    retention_days,
                    now,
                    Some(&tracker),
                );
                let _ = ack.send(removed);
            }
            LogWriterCommand::Shutdown(ack) => {
                flush_and_drop_log_writer(&mut state, &tracker);
                let _ = ack.send(());
                return;
            }
        }
    }
    flush_and_drop_log_writer(&mut state, &tracker);
}

struct AsyncLogWriterInner {
    tx: Option<mpsc::Sender<LogWriterCommand>>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    dropped_events: AtomicU64,
    write_errors: Arc<AtomicU64>,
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
    inner: Arc<AsyncLogWriterInner>,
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
