use metrics::{counter, gauge, histogram};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

const MAX_ARCHIVE_FORMATS: usize = 32;

struct BoundedArchiveActiveMap {
    max_formats: usize,
    counts: HashMap<&'static str, u64>,
}

impl BoundedArchiveActiveMap {
    fn new(max_formats: usize) -> Self {
        Self {
            max_formats: max_formats.max(1),
            counts: HashMap::new(),
        }
    }

    fn resolve_key(&self, format: &'static str) -> &'static str {
        if format == "other"
            || self.counts.contains_key(format)
            || self.counts.len() < self.max_formats
        {
            format
        } else {
            "other"
        }
    }

    fn inc(&mut self, format: &'static str) -> (&'static str, u64) {
        let key = self.resolve_key(format);
        let entry = self.counts.entry(key).or_insert(0);
        *entry = entry.saturating_add(1);
        (key, *entry)
    }

    fn dec(&mut self, format: &'static str) -> (&'static str, u64) {
        let key = self.resolve_key(format);
        let entry = self.counts.entry(key).or_insert(0);
        *entry = entry.saturating_sub(1);
        (key, *entry)
    }
}

static ARCHIVE_DOWNLOADS_ACTIVE: LazyLock<Mutex<BoundedArchiveActiveMap>> =
    LazyLock::new(|| Mutex::new(BoundedArchiveActiveMap::new(MAX_ARCHIVE_FORMATS)));

/// Normalizes an updater channel string to a strictly bounded label set (`stable` or `dev`).
#[must_use]
pub fn updater_channel_label(channel: &str) -> &'static str {
    if channel.trim().eq_ignore_ascii_case("dev") {
        "dev"
    } else {
        "stable"
    }
}

pub fn record_updater_check(channel: &str, outcome: &'static str, duration: Duration) {
    let channel_label = updater_channel_label(channel);
    counter!(
        "strmflow_updater_checks_total",
        "channel" => channel_label,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_updater_check_duration_seconds",
        "channel" => channel_label,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_updater_apply(capability: &'static str, outcome: &'static str, duration: Duration) {
    counter!(
        "strmflow_updater_applies_total",
        "capability" => capability,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_updater_apply_duration_seconds",
        "capability" => capability,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_updater_restart_lease_expiration() {
    counter!("strmflow_updater_restart_lease_expirations_total").increment(1);
}

pub fn inc_archive_downloads_active(format: &'static str) {
    let (label, count) = ARCHIVE_DOWNLOADS_ACTIVE.lock().inc(format);
    gauge!("strmflow_archive_downloads_active", "format" => label).set(count as f64);
}

pub fn dec_archive_downloads_active(format: &'static str) {
    let (label, count) = ARCHIVE_DOWNLOADS_ACTIVE.lock().dec(format);
    gauge!("strmflow_archive_downloads_active", "format" => label).set(count as f64);
}

pub fn record_archive_download_bytes(format: &'static str, bytes: u64) {
    if bytes > 0 {
        counter!("strmflow_archive_download_bytes_total", "format" => format).increment(bytes);
    }
}

pub fn record_archive_download_finished(
    format: &'static str,
    mode: &'static str,
    outcome: &'static str,
    duration: Duration,
) {
    counter!(
        "strmflow_archive_downloads_total",
        "format" => format,
        "mode" => mode,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_archive_download_duration_seconds",
        "format" => format,
        "mode" => mode,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

/// Shared byte counter for streaming archive producers so chunk senders can update
/// `strmflow_archive_download_bytes_total` live while keeping an exact total for logging.
#[derive(Debug, Clone)]
pub struct ArchiveByteTracker {
    format: &'static str,
    bytes_sent: Arc<AtomicU64>,
}

impl ArchiveByteTracker {
    pub fn add(&self, bytes: u64) {
        if bytes > 0 {
            let _ = self
                .bytes_sent
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                    Some(cur.saturating_add(bytes))
                });
            record_archive_download_bytes(self.format, bytes);
        }
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.bytes_sent.load(Ordering::Relaxed)
    }
}

/// RAII guard for spawned archive producer tasks that keeps `strmflow_archive_downloads_active`
/// balanced even if the task is aborted or panics before calling `finish`.
pub struct ArchiveDownloadGuard {
    format: &'static str,
    mode: &'static str,
    started_at: Instant,
    byte_tracker: ArchiveByteTracker,
    finished: bool,
}

impl ArchiveDownloadGuard {
    #[must_use]
    pub fn new(format: &'static str, mode: &'static str) -> Self {
        inc_archive_downloads_active(format);
        Self {
            format,
            mode,
            started_at: Instant::now(),
            byte_tracker: ArchiveByteTracker {
                format,
                bytes_sent: Arc::new(AtomicU64::new(0)),
            },
            finished: false,
        }
    }

    #[must_use]
    pub fn byte_tracker(&self) -> ArchiveByteTracker {
        self.byte_tracker.clone()
    }

    pub fn finish(mut self, outcome: &'static str) -> (u64, Duration) {
        self.finished = true;
        let elapsed = self.started_at.elapsed();
        let bytes_sent = self.byte_tracker.total_bytes();
        record_archive_download_finished(self.format, self.mode, outcome, elapsed);
        (bytes_sent, elapsed)
    }
}

impl Drop for ArchiveDownloadGuard {
    fn drop(&mut self) {
        dec_archive_downloads_active(self.format);
        if !self.finished {
            record_archive_download_finished(
                self.format,
                self.mode,
                "error",
                self.started_at.elapsed(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_channel_label_sanitizes_whitespace_case_and_unknown_values() {
        assert_eq!(updater_channel_label("dev"), "dev");
        assert_eq!(updater_channel_label("DEV"), "dev");
        assert_eq!(updater_channel_label("Dev"), "dev");
        assert_eq!(updater_channel_label("  dev\t\n "), "dev");

        assert_eq!(updater_channel_label("stable"), "stable");
        assert_eq!(updater_channel_label("STABLE"), "stable");
        assert_eq!(updater_channel_label(""), "stable");
        assert_eq!(updater_channel_label("   "), "stable");
        assert_eq!(updater_channel_label("dev-rc1"), "stable");
        assert_eq!(updater_channel_label("nightly"), "stable");
        assert_eq!(updater_channel_label("v1.2.3\nlabel=\"bad\""), "stable");
    }

    #[test]
    fn archive_byte_tracker_ignores_zero_and_accumulates_concurrently() {
        let guard = ArchiveDownloadGuard::new("zip", "full");
        let tracker = guard.byte_tracker();
        tracker.add(0);
        assert_eq!(tracker.total_bytes(), 0);

        std::thread::scope(|scope| {
            for _ in 0..4 {
                let t = tracker.clone();
                scope.spawn(move || {
                    for _ in 0..25 {
                        t.add(0);
                        t.add(10);
                    }
                });
            }
        });

        assert_eq!(tracker.total_bytes(), 1000);
        let (bytes, _elapsed) = guard.finish("completed");
        assert_eq!(bytes, 1000);
    }

    #[test]
    fn archive_download_guard_drop_without_finish_records_error_and_updater_metrics_render() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");

        // Dropping ArchiveDownloadGuard without finish() must record outcome="error".
        {
            let guard = ArchiveDownloadGuard::new("tar_unit", "partial_unit");
            guard.byte_tracker().add(512);
        }

        record_archive_download_bytes("tar_unit", 0);
        record_updater_check("  DEV ", "up_to_date_unit", Duration::from_millis(30));
        record_updater_check("unknown-channel", "error_unit", Duration::from_millis(15));
        record_updater_apply("native_unit", "ok_unit", Duration::from_millis(80));
        record_updater_restart_lease_expiration();

        let rendered = handle.render();
        for expected in [
            "strmflow_archive_downloads_active{format=\"tar_unit\"} 0",
            "strmflow_archive_downloads_total{format=\"tar_unit\",mode=\"partial_unit\",outcome=\"error\"}",
            "strmflow_archive_download_bytes_total{format=\"tar_unit\"} 512",
            "strmflow_archive_download_duration_seconds_count{format=\"tar_unit\",mode=\"partial_unit\",outcome=\"error\"}",
            "strmflow_updater_checks_total{channel=\"dev\",outcome=\"up_to_date_unit\"}",
            "strmflow_updater_checks_total{channel=\"stable\",outcome=\"error_unit\"}",
            "strmflow_updater_applies_total{capability=\"native_unit\",outcome=\"ok_unit\"}",
            "strmflow_updater_restart_lease_expirations_total",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered Prometheus output"
            );
        }
    }

    #[test]
    fn archive_byte_tracker_saturates_on_u64_max_and_active_map_prevents_underflow() {
        let tracker = ArchiveByteTracker {
            format: "zip_sat_unit",
            bytes_sent: Arc::new(AtomicU64::new(u64::MAX - 5)),
        };
        tracker.add(100);
        assert_eq!(tracker.total_bytes(), u64::MAX);

        let mut map = BoundedArchiveActiveMap::new(1);
        assert_eq!(map.inc("zip"), ("zip", 1));
        assert_eq!(map.inc("tar"), ("other", 1));
        assert_eq!(map.dec("tar"), ("other", 0));
        assert_eq!(map.dec("tar"), ("other", 0));
    }
}
