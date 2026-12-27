use super::disk::{has_parent_dir_component, DiskLogErrorTracker};
use crate::models::LoggingConfig;
use chrono::{DateTime, Local, NaiveDate, Utc};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Returns `true` iff `file_name` matches `strmflow-*.log`.
pub fn is_strmflow_log_file(file_name: &str) -> bool {
    file_name.starts_with("strmflow-") && file_name.ends_with(".log")
}

pub(super) fn parse_log_file_date(file_name: &str) -> Option<NaiveDate> {
    let rest = file_name.strip_prefix("strmflow-")?;
    let date_prefix = rest.get(..10)?;
    let tail = rest.get(10..)?;
    let valid_tail = tail == ".log"
        || tail
            .strip_prefix('.')
            .and_then(|s| s.strip_suffix(".log"))
            .is_some_and(|idx| !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()));
    if !valid_tail {
        return None;
    }
    NaiveDate::parse_from_str(date_prefix, "%Y-%m-%d").ok()
}

fn record_retention_io_error(
    operation: &'static str,
    path: &Path,
    err: &std::io::Error,
    tracker: Option<&DiskLogErrorTracker>,
) {
    if let Some(tracker) = tracker {
        tracker.record_error(operation, path, err);
    } else {
        tracing::warn!(
            operation = operation,
            path = %path.display(),
            error = %err,
            "Disk log retention I/O failure"
        );
    }
}

fn remove_log_file_with_tracker(path: &Path, tracker: Option<&DiskLogErrorTracker>) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(err) => {
            record_retention_io_error("remove_file", path, &err, tracker);
            false
        }
    }
}

fn is_valid_log_dir(log_dir: &Path) -> bool {
    if has_parent_dir_component(log_dir) {
        return false;
    }
    let clean_dir = crate::path_confinement::strip_trailing_separators(log_dir);
    std::fs::symlink_metadata(&clean_dir)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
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
    if !is_valid_log_dir(log_dir) {
        return 0;
    }
    let rd = match std::fs::read_dir(log_dir) {
        Ok(rd) => rd,
        Err(err) => {
            record_retention_io_error("read_dir", log_dir, &err, tracker);
            return 0;
        }
    };
    for entry_res in rd {
        let entry = match entry_res {
            Ok(entry) => entry,
            Err(err) => {
                record_retention_io_error("read_dir_entry", log_dir, &err, tracker);
                continue;
            }
        };
        let is_regular_file = entry
            .file_type()
            .is_ok_and(|ft| ft.is_file() && !ft.is_symlink());
        if !is_regular_file {
            continue;
        }
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if is_strmflow_log_file(name_str) && remove_log_file_with_tracker(&entry.path(), tracker) {
            removed += 1;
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
    if !is_valid_log_dir(log_dir) {
        return 0;
    }
    let today = now.date_naive();
    let retention_days_i64 = i64::try_from(retention_days).unwrap_or(i64::MAX);
    let cutoff_sys: Option<SystemTime> = SystemTime::from(now)
        .checked_sub(Duration::from_secs(retention_days.saturating_mul(86400)));

    let rd = match std::fs::read_dir(log_dir) {
        Ok(rd) => rd,
        Err(err) => {
            record_retention_io_error("read_dir", log_dir, &err, tracker);
            return 0;
        }
    };
    for entry_res in rd {
        let entry = match entry_res {
            Ok(entry) => entry,
            Err(err) => {
                record_retention_io_error("read_dir_entry", log_dir, &err, tracker);
                continue;
            }
        };
        let is_regular_file = entry
            .file_type()
            .is_ok_and(|ft| ft.is_file() && !ft.is_symlink());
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

        let entry_path = entry.path();
        let expired = if let Some(file_date) = parse_log_file_date(name_str) {
            (today - file_date).num_days() > retention_days_i64
        } else if let Some(cutoff) = cutoff_sys {
            std::fs::symlink_metadata(&entry_path)
                .ok()
                .filter(|m| m.file_type().is_file() && !m.file_type().is_symlink())
                .and_then(|m| m.modified().ok())
                .is_some_and(|mtime| mtime < cutoff)
        } else {
            false
        };

        if expired && remove_log_file_with_tracker(&entry_path, tracker) {
            removed += 1;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_log_file_date_leap_year_and_mtime_fallback_cleanup() {
        assert_eq!(
            parse_log_file_date("strmflow-2024-02-29.log"),
            NaiveDate::from_ymd_opt(2024, 2, 29)
        );
        assert_eq!(parse_log_file_date("strmflow-2025-02-29.log"), None);

        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();

        // Non-dated strmflow-*.log falls back to mtime comparison against cutoff_sys.
        let custom_log = log_dir.join("strmflow-custom.log");
        std::fs::write(&custom_log, "custom\n").unwrap();
        // A subdirectory whose name matches strmflow-*.log must never be deleted.
        let dir_named_log = log_dir.join("strmflow-2020-01-01.log");
        std::fs::create_dir_all(&dir_named_log).unwrap();

        let future_now = Utc::now() + chrono::Duration::days(30);
        assert_eq!(cleanup_expired_logs_in_dir(&log_dir, 7, future_now), 1);
        assert!(!custom_log.exists());
        assert!(dir_named_log.is_dir());

        // clear_log_files_in_dir must also skip the directory named strmflow-*.log.
        assert_eq!(clear_log_files_in_dir(&log_dir), 0);
        assert!(dir_named_log.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn test_retention_and_clear_ignore_symlink_dir_with_trailing_slash() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let real_dir = tmp.path().join("real");
        std::fs::create_dir_all(&real_dir).unwrap();
        let old_log = real_dir.join("strmflow-2020-01-01.log");
        std::fs::write(&old_log, "old\n").unwrap();

        let link_dir = tmp.path().join("link");
        symlink(&real_dir, &link_dir).unwrap();
        let trailing = std::path::PathBuf::from(format!("{}/", link_dir.display()));

        assert_eq!(cleanup_expired_logs_in_dir(&trailing, 7, Utc::now()), 0);
        assert_eq!(clear_log_files_in_dir(&trailing), 0);
        assert!(old_log.exists());
    }

    #[test]
    fn test_parse_log_file_date_validates_rotated_and_rejects_malformed_suffixes() {
        assert_eq!(
            parse_log_file_date("strmflow-2026-05-01.log"),
            NaiveDate::from_ymd_opt(2026, 5, 1)
        );
        assert_eq!(
            parse_log_file_date("strmflow-2026-05-01.42.log"),
            NaiveDate::from_ymd_opt(2026, 5, 1)
        );
        for bad in [
            "strmflow-2026-05-01-notes.log",
            "strmflow-2026-05-01.abc.log",
            "strmflow-2026-05-01..log",
            "strmflow-2026-05-01.log.bak",
            "strmflow-2026-05-01",
        ] {
            assert_eq!(
                parse_log_file_date(bad),
                None,
                "expected {:?} to fail dated log parsing",
                bad
            );
        }
    }

    #[test]
    fn test_retention_rejects_parent_dir_traversal_and_handles_max_retention_days() {
        let tmp = tempfile::tempdir().unwrap();
        let real_dir = tmp.path().join("logs");
        std::fs::create_dir_all(&real_dir).unwrap();
        let old_log = real_dir.join("strmflow-2020-01-01.log");
        std::fs::write(&old_log, "old\n").unwrap();

        let traversal = tmp.path().join("sub").join("..").join("logs");
        assert_eq!(cleanup_expired_logs_in_dir(&traversal, 7, Utc::now()), 0);
        assert_eq!(clear_log_files_in_dir(&traversal), 0);
        assert!(old_log.exists());

        // Huge retention_days must not overflow or delete files.
        assert_eq!(
            cleanup_expired_logs_in_dir(&real_dir, u64::MAX, Utc::now()),
            0
        );
        assert!(old_log.exists());
    }
}
