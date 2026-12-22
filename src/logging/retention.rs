use super::disk::DiskLogErrorTracker;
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
    let clean_dir = crate::path_confinement::strip_trailing_separators(log_dir);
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
    let clean_dir = crate::path_confinement::strip_trailing_separators(log_dir);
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
