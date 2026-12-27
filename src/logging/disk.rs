use super::redact::sanitize_disk_log_line;
use parking_lot::Mutex;
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const DISK_LOG_WARN_INTERVAL: Duration = Duration::from_secs(30);
const MAX_DAILY_LOG_ROTATIONS: u64 = 10_000;

fn is_safe_log_date_segment(date: &str) -> bool {
    !date.is_empty()
        && date.len() <= 32
        && date
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn has_parent_dir_component(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

#[derive(Debug, Clone)]
pub(crate) struct LogWriteEntry {
    pub log_dir: PathBuf,
    pub date: String,
    pub line: String,
    pub max_size_bytes: u64,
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
        let total_errors = self
            .write_errors
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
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
    pub(super) log_dir: PathBuf,
    pub(super) date: String,
    pub(super) writer: BufWriter<W>,
    pub(super) current_size: u64,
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

pub(super) fn flush_and_drop_log_writer<W: Write>(
    state: &mut Option<OpenLogFile<W>>,
    tracker: &DiskLogErrorTracker,
) {
    if let Some(mut open) = state.take() {
        flush_open_log(&mut open, tracker);
    }
}

fn next_rotation_path_with_limit(
    log_dir: &Path,
    date: &str,
    max_rotations: u64,
) -> Option<PathBuf> {
    let limit = max_rotations.max(1);
    for idx in 1..=limit {
        let candidate = log_dir.join(format!("strmflow-{}.{}.log", date, idx));
        if matches!(
            std::fs::symlink_metadata(&candidate),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound
        ) {
            return Some(candidate);
        }
    }
    None
}

fn next_rotation_path(log_dir: &Path, date: &str) -> Option<PathBuf> {
    next_rotation_path_with_limit(log_dir, date, MAX_DAILY_LOG_ROTATIONS)
}

fn verify_opened_regular_log_file(file: &std::fs::File, path: &Path) -> std::io::Result<u64> {
    let file_meta = file.metadata()?;
    if !file_meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because opened target is not a regular file",
        ));
    }
    let path_meta = std::fs::symlink_metadata(path)?;
    if path_meta.file_type().is_symlink() || !path_meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because target log path changed to non-regular file or symlink",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file_meta.dev() != path_meta.dev() || file_meta.ino() != path_meta.ino() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing disk log write because target log file inode changed during open",
            ));
        }
    }
    Ok(file_meta.len())
}

pub(super) fn open_daily_log_file(
    log_dir: &Path,
    date: &str,
    tracker: &DiskLogErrorTracker,
) -> Option<OpenLogFile> {
    if !is_safe_log_date_segment(date) {
        let err = std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because date segment is invalid",
        );
        tracker.record_error("invalid_date", log_dir, &err);
        return None;
    }
    if has_parent_dir_component(log_dir) {
        let err = std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because log_dir contains parent directory traversal",
        );
        tracker.record_error("invalid_log_dir", log_dir, &err);
        return None;
    }
    let clean_dir = crate::path_confinement::strip_trailing_separators(log_dir);
    if std::fs::symlink_metadata(&clean_dir).is_ok_and(|m| m.file_type().is_symlink()) {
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
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        let err = std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing disk log write because target log file is a symlink",
        );
        tracker.record_error("open_symlink_file", &path, &err);
        return None;
    }
    let mut open_options = std::fs::OpenOptions::new();
    open_options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_options.mode(0o600);
    }
    let file = match open_options.open(&path) {
        Ok(file) => file,
        Err(err) => {
            tracker.record_error("open", &path, &err);
            return None;
        }
    };
    let current_size = match verify_opened_regular_log_file(&file, &path) {
        Ok(size) => size,
        Err(err) => {
            tracker.record_error("verify_open", &path, &err);
            return None;
        }
    };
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
    let sanitized_line = sanitize_disk_log_line(&entry.line);
    let needs_open = match state {
        Some(open) => open.log_dir != entry.log_dir || open.date != entry.date,
        None => true,
    };
    if needs_open {
        flush_and_drop_log_writer(state, tracker);
        *state = open_daily_log_file(&entry.log_dir, &entry.date, tracker);
    }

    let incoming_bytes = (sanitized_line.len() as u64).saturating_add(1);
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
        if std::fs::symlink_metadata(&active_path).is_ok_and(|m| m.file_type().is_file()) {
            match next_rotation_path(&entry.log_dir, &entry.date) {
                Some(rotated_path) => {
                    if let Err(err) = std::fs::rename(&active_path, &rotated_path) {
                        tracker.record_error("rename", &active_path, &err);
                        return;
                    }
                }
                None => {
                    let err = std::io::Error::other("daily log rotation limit reached");
                    tracker.record_error("rotate_limit", &active_path, &err);
                    return;
                }
            }
        }
        *state = open_daily_log_file(&entry.log_dir, &entry.date, tracker);
    }

    if let Some(open) = state.as_mut() {
        write_line_to_open_log(open, &sanitized_line, incoming_bytes, tracker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct CaptureBuf(Arc<Mutex<Vec<u8>>>);

    impl Write for CaptureBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureBuf {
        type Writer = CaptureBuf;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn test_open_daily_log_initializes_existing_file_size_for_immediate_rotation() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let active = log_dir.join("strmflow-2026-05-01.log");
        std::fs::write(&active, "preexisting-content-20\n").unwrap();

        let counter = Arc::new(AtomicU64::new(0));
        let tracker = DiskLogErrorTracker::new(counter, DISK_LOG_WARN_INTERVAL);
        let mut state: Option<OpenLogFile> = None;

        // Existing file is 23 bytes; writing 6 more bytes exceeds max_size_bytes=25 and rotates immediately.
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-05-01".to_string(),
                line: "fresh".to_string(),
                max_size_bytes: 25,
            },
            &tracker,
        );
        flush_and_drop_log_writer(&mut state, &tracker);

        assert_eq!(
            std::fs::read_to_string(log_dir.join("strmflow-2026-05-01.1.log")).unwrap(),
            "preexisting-content-20\n"
        );
        assert_eq!(std::fs::read_to_string(&active).unwrap(), "fresh\n");
    }

    #[test]
    fn test_disk_log_error_tracker_reports_suppressed_count_after_window_resets() {
        let buf = CaptureBuf::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("warn"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );
        let _guard = tracing::subscriber::set_default(subscriber);

        let counter = Arc::new(AtomicU64::new(0));
        let mut tracker = DiskLogErrorTracker::new(Arc::clone(&counter), Duration::from_secs(60));
        let err = std::io::Error::other("io failure");

        // First error warns immediately; next two are suppressed within the 60s window.
        tracker.record_error("write", Path::new("/tmp/a.log"), &err);
        tracker.record_error("write", Path::new("/tmp/a.log"), &err);
        tracker.record_error("write", Path::new("/tmp/a.log"), &err);
        assert_eq!(
            tracker.suppressed_since_last_warn.load(Ordering::Relaxed),
            2
        );

        // Zero the warn interval while keeping last_warn_at = Some(prev) so the
        // Some(prev) >= warn_interval branch is exercised regardless of host uptime.
        assert!(tracker.last_warn_at.lock().is_some());
        tracker.warn_interval = Duration::ZERO;
        tracker.record_error("flush", Path::new("/tmp/a.log"), &err);
        assert_eq!(counter.load(Ordering::Relaxed), 4);
        assert_eq!(
            tracker.suppressed_since_last_warn.load(Ordering::Relaxed),
            0
        );

        let out = String::from_utf8(buf.0.lock().clone()).unwrap();
        let lines: Vec<serde_json::Value> = out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["fields"]["suppressed_warnings"].as_u64(), Some(0));
        assert_eq!(lines[1]["fields"]["suppressed_warnings"].as_u64(), Some(2));
        assert_eq!(lines[1]["fields"]["write_errors"].as_u64(), Some(4));
    }

    #[cfg(unix)]
    #[test]
    fn test_open_daily_log_refuses_symlink_dir_with_trailing_separator() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let real_dir = tmp.path().join("real");
        std::fs::create_dir_all(&real_dir).unwrap();
        let link_dir = tmp.path().join("link");
        symlink(&real_dir, &link_dir).unwrap();

        let trailing = PathBuf::from(format!("{}/", link_dir.display()));
        let counter = Arc::new(AtomicU64::new(0));
        let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), DISK_LOG_WARN_INTERVAL);
        assert!(open_daily_log_file(&trailing, "2026-05-01", &tracker).is_none());
        assert_eq!(counter.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_open_daily_log_rejects_invalid_date_and_bounds_rotation_slots() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();

        let counter = Arc::new(AtomicU64::new(0));
        let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), DISK_LOG_WARN_INTERVAL);

        for bad_date in [
            "",
            "../escape",
            "2026/05/01",
            r"2026\05\01",
            "2026-05-01\0",
            "2026-05-01\n",
            "2026-05-01.extra",
        ] {
            assert!(
                open_daily_log_file(&log_dir, bad_date, &tracker).is_none(),
                "expected invalid date {:?} to be rejected",
                bad_date
            );
        }
        assert_eq!(counter.load(Ordering::Relaxed), 7);

        std::fs::write(log_dir.join("strmflow-2026-05-02.1.log"), "one").unwrap();
        std::fs::write(log_dir.join("strmflow-2026-05-02.2.log"), "two").unwrap();
        assert_eq!(
            next_rotation_path_with_limit(&log_dir, "2026-05-02", 2),
            None
        );
        assert_eq!(
            next_rotation_path_with_limit(&log_dir, "2026-05-02", 3),
            Some(log_dir.join("strmflow-2026-05-02.3.log"))
        );
    }

    #[test]
    fn test_disk_sink_rejects_parent_dir_and_redacts_secrets_and_newlines() {
        let tmp = tempfile::tempdir().unwrap();
        let traversal_dir = tmp.path().join("a").join("..").join("b");
        let counter = Arc::new(AtomicU64::new(0));
        let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), DISK_LOG_WARN_INTERVAL);
        assert!(open_daily_log_file(&traversal_dir, "2026-05-03", &tracker).is_none());
        assert_eq!(counter.load(Ordering::Relaxed), 1);

        let log_dir = tmp.path().join("logs");
        let mut state: Option<OpenLogFile> = None;
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-05-03".to_string(),
                line: "Authorization: Bearer disk_secret_tok\nCookie: sid=cookie_secret\r\n"
                    .to_string(),
                max_size_bytes: 0,
            },
            &tracker,
        );
        flush_and_drop_log_writer(&mut state, &tracker);

        let log_file = log_dir.join("strmflow-2026-05-03.log");
        let content = std::fs::read_to_string(&log_file).unwrap();
        assert_eq!(content.lines().count(), 1, "newlines must be flattened");
        assert!(!content.contains("disk_secret_tok"), "got: {content}");
        assert!(!content.contains("cookie_secret"), "got: {content}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&log_file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "newly created log file should be mode 0600");
        }
    }
}
