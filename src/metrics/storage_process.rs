use metrics::{counter, gauge, histogram};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SQLITE_ACTIVE_READERS: AtomicU64 = AtomicU64::new(0);

pub fn record_sqlite_reader_wait(wait: Duration) {
    histogram!("strmflow_sqlite_reader_wait_seconds").record(wait.as_secs_f64());
}

pub fn inc_sqlite_active_readers() {
    let prev = SQLITE_ACTIVE_READERS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            Some(cur.saturating_add(1))
        })
        .unwrap_or(0);
    gauge!("strmflow_sqlite_active_readers").set(prev.saturating_add(1) as f64);
}

pub fn dec_sqlite_active_readers() {
    let prev = SQLITE_ACTIVE_READERS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            Some(cur.saturating_sub(1))
        })
        .unwrap_or(0);
    gauge!("strmflow_sqlite_active_readers").set(prev.saturating_sub(1) as f64);
}

pub fn record_sqlite_writer_wait(wait: Duration) {
    histogram!("strmflow_sqlite_writer_wait_seconds").record(wait.as_secs_f64());
}

/// Increments the bounded counter for JSON deserialization failures on JSON-backed SQLite tables.
pub fn record_db_json_deserialize_error(table: &str) {
    let table_label: &'static str = match table {
        "sync_tasks" => "sync_tasks",
        "pending_approvals" => "pending_approvals",
        "sync_history" => "sync_history",
        "gd_accounts" => "gd_accounts",
        "gd_account_pools" => "gd_account_pools",
        "workflows" => "workflows",
        "workflow_runs" => "workflow_runs",
        _ => "other",
    };
    counter!(
        "strmflow_db_json_deserialize_errors_total",
        "table" => table_label
    )
    .increment(1);
}

/// Refreshes lightweight scrape-time gauges without acquiring any SQLite locks.
pub fn refresh_scrape_gauges(started_at: Instant, wal_size_bytes: u64) {
    gauge!("strmflow_process_uptime_seconds").set(started_at.elapsed().as_secs_f64());
    gauge!("strmflow_sqlite_wal_size_bytes").set(wal_size_bytes as f64);
}

/// Increments the monotonic counter for dropped async disk log events.
pub fn record_log_dropped_event() {
    counter!("strmflow_log_dropped_events_total").increment(1);
}

/// Increments the monotonic counter for async disk log I/O errors.
pub fn record_log_write_error() {
    counter!("strmflow_log_write_errors_total").increment(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_json_deserialize_error_enforces_bounded_table_labels_and_renders_storage_metrics() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");

        for known in [
            "sync_tasks",
            "pending_approvals",
            "sync_history",
            "gd_accounts",
            "gd_account_pools",
            "workflows",
            "workflow_runs",
        ] {
            record_db_json_deserialize_error(known);
        }
        // Unknown or adversarial table names must collapse to "other" to protect cardinality.
        record_db_json_deserialize_error("untrusted_table_xyz");
        record_db_json_deserialize_error("sync_tasks\",evil=\"1");

        record_sqlite_reader_wait(Duration::from_millis(5));
        inc_sqlite_active_readers();
        dec_sqlite_active_readers();
        record_sqlite_writer_wait(Duration::from_millis(9));
        refresh_scrape_gauges(Instant::now(), 4096);
        record_log_dropped_event();
        record_log_write_error();

        let rendered = handle.render();
        for known in [
            "sync_tasks",
            "pending_approvals",
            "sync_history",
            "gd_accounts",
            "gd_account_pools",
            "workflows",
            "workflow_runs",
            "other",
        ] {
            let expected =
                format!("strmflow_db_json_deserialize_errors_total{{table=\"{known}\"}}");
            assert!(
                rendered.contains(&expected),
                "expected {expected:?} in rendered output"
            );
        }
        assert!(!rendered.contains("untrusted_table_xyz"));
        for expected in [
            "strmflow_sqlite_reader_wait_seconds_count",
            "strmflow_sqlite_active_readers",
            "strmflow_sqlite_writer_wait_seconds_count",
            "strmflow_process_uptime_seconds",
            "strmflow_sqlite_wal_size_bytes",
            "strmflow_log_dropped_events_total",
            "strmflow_log_write_errors_total",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered output"
            );
        }
    }

    #[test]
    fn sqlite_active_readers_gauge_saturates_at_zero_on_extra_decrement() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");
        dec_sqlite_active_readers();
        dec_sqlite_active_readers();
        assert_eq!(SQLITE_ACTIVE_READERS.load(Ordering::Relaxed), 0);
        let rendered = handle.render();
        assert!(rendered.contains("strmflow_sqlite_active_readers 0"));
    }
}
