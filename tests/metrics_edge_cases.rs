use metrics_exporter_prometheus::PrometheusHandle;
use parking_lot::Mutex;
use std::time::{Duration, Instant};
use strmflow::metrics::{
    dec_active_job, dec_archive_downloads_active, dec_sqlite_active_readers,
    dec_sse_active_clients, drain_join_set, http_status_class, inc_active_job,
    inc_archive_downloads_active, inc_sqlite_active_readers, inc_sse_active_clients,
    install_prometheus_recorder, normalize_http_method, reap_join_set_finished,
    record_archive_download_bytes, record_archive_download_finished, record_background_error,
    record_background_task_panic, record_circuit_breaker_trigger, record_db_json_deserialize_error,
    record_gdrive_api_call, record_gdrive_download_size_limit_rejection, record_gdrive_pool_error,
    record_gdrive_rate_slot_wait, record_gdrive_retry, record_http_request,
    record_integration_request, record_join_error, record_join_result, record_log_dropped_event,
    record_log_write_error, record_notify_delivery, record_notify_dropped,
    record_oversized_meta_action, record_oversized_meta_skipped, record_sqlite_reader_wait,
    record_sqlite_writer_wait, record_sse_dropped_events, record_sync_incremental_overflow,
    record_sync_run, record_updater_apply, record_updater_check,
    record_updater_restart_lease_expiration, record_watch_renewal, record_workflow_run,
    refresh_scrape_gauges, set_notify_queue_depth, set_pending_approval_batches,
    set_pending_oversized_meta_batches, updater_channel_label, ArchiveDownloadGuard,
    BackgroundPanicLogSink,
};

#[derive(Default)]
struct RecordingPanicSink {
    events: Mutex<Vec<(&'static str, String)>>,
}

impl RecordingPanicSink {
    fn snapshot(&self) -> Vec<(&'static str, String)> {
        self.events.lock().clone()
    }
}

impl BackgroundPanicLogSink for RecordingPanicSink {
    fn emit_background_panic_log(&self, pool: &'static str, message: &str) {
        self.events.lock().push((pool, message.to_string()));
    }
}

fn metric_value(snapshot: &str, metric_name: &str, labels: &[(&str, &str)]) -> Option<f64> {
    for line in snapshot.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (head, raw_value) = line.rsplit_once(' ')?;
        if labels.is_empty() {
            if head == metric_name {
                return raw_value.parse::<f64>().ok();
            }
            continue;
        }
        let Some(rest) = head.strip_prefix(metric_name) else {
            continue;
        };
        if !rest.starts_with('{') || !rest.ends_with('}') {
            continue;
        }
        let inner = &rest[1..rest.len() - 1];
        let matched = labels
            .iter()
            .all(|(k, v)| inner.contains(&format!(r#"{k}="{v}""#)));
        if matched {
            return raw_value.parse::<f64>().ok();
        }
    }
    None
}

fn assert_help_and_type(snapshot: &str, name: &str, metric_type: &str) {
    assert!(
        snapshot.contains(&format!("# HELP {name} ")),
        "missing # HELP header for {name} in snapshot"
    );
    assert!(
        snapshot.contains(&format!("# TYPE {name} {metric_type}")),
        "missing # TYPE {name} {metric_type} header in snapshot"
    );
}

fn verify_concurrent_recorder_install_and_zero_initialized_counters() -> PrometheusHandle {
    let handles: Vec<PrometheusHandle> = std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for _ in 0..8 {
            threads.push(scope.spawn(|| {
                install_prometheus_recorder().expect("concurrent recorder install must succeed")
            }));
        }
        threads
            .into_iter()
            .map(|t| t.join().expect("installer thread must not panic"))
            .collect()
    });

    let primary = handles[0].clone();
    let initial = primary.render();
    let mut initial_lines: Vec<&str> = initial.lines().filter(|l| !l.is_empty()).collect();
    initial_lines.sort_unstable();
    for handle in &handles[1..] {
        let rendered = handle.render();
        let mut lines: Vec<&str> = rendered.lines().filter(|l| !l.is_empty()).collect();
        lines.sort_unstable();
        assert_eq!(lines, initial_lines);
    }

    // Counters pre-initialized to 0 during description registration must appear immediately.
    for metric in [
        "strmflow_log_dropped_events_total",
        "strmflow_log_write_errors_total",
        "strmflow_updater_restart_lease_expirations_total",
    ] {
        assert_help_and_type(&initial, metric, "counter");
        assert_eq!(
            metric_value(&initial, metric, &[]),
            Some(0.0),
            "{metric} should start at 0 immediately after installation"
        );
    }

    primary
}

fn verify_http_delivery_and_label_escaping(handle: &PrometheusHandle) {
    // Route with quotes and backslash verifies Prometheus text exposition escaping.
    record_http_request(
        normalize_http_method("PROPFIND"),
        r#"/api/items/"quoted"\path"#.to_string(),
        http_status_class(99),
        Duration::ZERO,
    );
    record_http_request(
        normalize_http_method("GET"),
        "/api/health".to_string(),
        http_status_class(200),
        Duration::from_millis(40),
    );
    record_integration_request("emby", "success", Duration::from_millis(120));
    record_integration_request("telegram", "timeout", Duration::ZERO);

    // Zero skipped events must be a no-op and not emit a series or increment.
    record_sse_dropped_events(0);
    let before_sse = handle.render();
    assert_eq!(
        metric_value(&before_sse, "strmflow_sse_dropped_events_total", &[]),
        None
    );

    inc_sse_active_clients();
    inc_sse_active_clients();
    dec_sse_active_clients();
    record_sse_dropped_events(7);
    record_sse_dropped_events(0);
    record_sse_dropped_events(3);

    set_notify_queue_depth(12);
    set_notify_queue_depth(4);
    record_notify_dropped("queue_full");
    record_notify_dropped("shutdown");
    record_notify_delivery("sync_summary", "delivered");
    record_notify_delivery("sync_summary", "failed");

    let snap = handle.render();
    assert_help_and_type(&snap, "strmflow_http_requests_total", "counter");
    assert_help_and_type(&snap, "strmflow_http_request_duration_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_integration_requests_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_integration_request_duration_seconds",
        "histogram",
    );
    assert_help_and_type(&snap, "strmflow_sse_active_clients", "gauge");
    assert_help_and_type(&snap, "strmflow_sse_dropped_events_total", "counter");
    assert_help_and_type(&snap, "strmflow_notify_queue_depth", "gauge");
    assert_help_and_type(&snap, "strmflow_notify_dropped_total", "counter");
    assert_help_and_type(&snap, "strmflow_notify_delivery_total", "counter");

    assert!(
        snap.contains(
            r#"strmflow_http_requests_total{method="OTHER",route="/api/items/\"quoted\"\\path",status_class="other"} 1"#
        ),
        "escaped route label should render in valid Prometheus text format:\n{snap}"
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_http_request_duration_seconds_bucket",
            &[
                ("method", "GET"),
                ("route", "/api/health"),
                ("status_class", "2xx"),
                ("le", "0.05")
            ]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_http_request_duration_seconds_bucket",
            &[
                ("method", "GET"),
                ("route", "/api/health"),
                ("status_class", "2xx"),
                ("le", "0.025")
            ]
        ),
        Some(0.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_http_request_duration_seconds_bucket",
            &[
                ("method", "GET"),
                ("route", "/api/health"),
                ("status_class", "2xx"),
                ("le", "+Inf")
            ]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_integration_requests_total",
            &[("target", "emby"), ("outcome", "success")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_sse_active_clients", &[]),
        Some(1.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_sse_dropped_events_total", &[]),
        Some(10.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_notify_queue_depth", &[]),
        Some(4.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_notify_dropped_total",
            &[("reason", "queue_full")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_notify_delivery_total",
            &[("job_kind", "sync_summary"), ("outcome", "delivered")]
        ),
        Some(1.0)
    );

    dec_sse_active_clients();
    assert_eq!(
        metric_value(&handle.render(), "strmflow_sse_active_clients", &[]),
        Some(0.0)
    );
}

fn verify_storage_process_and_table_sanitization(handle: &PrometheusHandle) {
    let known_tables = [
        "sync_tasks",
        "pending_approvals",
        "sync_history",
        "gd_accounts",
        "gd_account_pools",
        "workflows",
        "workflow_runs",
    ];
    for table in known_tables {
        record_db_json_deserialize_error(table);
    }

    // Unknown, empty, uppercase, and injection-like table names must collapse to "other".
    let unknown_tables = [
        "",
        "users",
        "SYNC_TASKS",
        "sync_tasks; DROP TABLE sync_tasks",
        "arbitrary_high_cardinality_table_999",
    ];
    for table in unknown_tables {
        record_db_json_deserialize_error(table);
    }

    record_sqlite_reader_wait(Duration::from_micros(600));
    inc_sqlite_active_readers();
    inc_sqlite_active_readers();
    dec_sqlite_active_readers();
    record_sqlite_writer_wait(Duration::from_millis(8));
    record_log_dropped_event();
    record_log_dropped_event();
    record_log_write_error();

    let started = Instant::now()
        .checked_sub(Duration::from_secs(12))
        .unwrap_or_else(Instant::now);
    refresh_scrape_gauges(started, 0);
    assert_eq!(
        metric_value(&handle.render(), "strmflow_sqlite_wal_size_bytes", &[]),
        Some(0.0)
    );
    refresh_scrape_gauges(started, 1_048_576);

    let snap = handle.render();
    assert_help_and_type(&snap, "strmflow_sqlite_reader_wait_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_sqlite_active_readers", "gauge");
    assert_help_and_type(&snap, "strmflow_sqlite_writer_wait_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_sqlite_wal_size_bytes", "gauge");
    assert_help_and_type(
        &snap,
        "strmflow_db_json_deserialize_errors_total",
        "counter",
    );
    assert_help_and_type(&snap, "strmflow_process_uptime_seconds", "gauge");

    for table in known_tables {
        assert_eq!(
            metric_value(
                &snap,
                "strmflow_db_json_deserialize_errors_total",
                &[("table", table)]
            ),
            Some(1.0),
            "expected deserialize error count 1 for known table {table}"
        );
    }
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_db_json_deserialize_errors_total",
            &[("table", "other")]
        ),
        Some(unknown_tables.len() as f64)
    );
    assert!(!snap.contains("arbitrary_high_cardinality_table_999"));
    assert!(!snap.contains("DROP TABLE"));

    // Verify SECONDS_BUCKETS are applied to *_seconds histograms (0.0005 .. 60).
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_sqlite_reader_wait_seconds_bucket",
            &[("le", "0.0005")]
        ),
        Some(0.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_sqlite_reader_wait_seconds_bucket",
            &[("le", "0.001")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_sqlite_reader_wait_seconds_bucket",
            &[("le", "60")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_sqlite_active_readers", &[]),
        Some(1.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_sqlite_wal_size_bytes", &[]),
        Some(1_048_576.0)
    );
    assert!(
        metric_value(&snap, "strmflow_process_uptime_seconds", &[]).unwrap_or(-1.0) >= 0.0,
        "process uptime gauge must be non-negative"
    );
    assert_eq!(
        metric_value(&snap, "strmflow_log_dropped_events_total", &[]),
        Some(2.0)
    );
    assert_eq!(
        metric_value(&snap, "strmflow_log_write_errors_total", &[]),
        Some(1.0)
    );
}

fn verify_sync_gdrive_and_duration_clamping(handle: &PrometheusHandle) {
    record_gdrive_api_call("ok", Duration::from_millis(15));
    record_gdrive_rate_slot_wait(Duration::from_millis(2));
    record_gdrive_retry("GET", "429");
    record_gdrive_pool_error("rate_limited");
    record_gdrive_download_size_limit_rejection("stream");

    // Negative, -0.0, and NaN durations must clamp cleanly to 0.0 without corrupting sum.
    record_sync_run("full_tree", "error", -5.0);
    record_sync_run("full_tree", "cancelled", -0.0);
    record_sync_run("full_tree", "success", f64::NAN);
    record_sync_run("full_tree", "success", 2.5);
    record_sync_incremental_overflow();

    for status in ["success", "partial", "failed", "cancelled"] {
        record_workflow_run(status, 0.25);
    }
    record_workflow_run("unknown_status_xyz", -3.0);
    record_workflow_run("", f64::NAN);

    inc_active_job("full_sync");
    inc_active_job("full_sync");
    dec_active_job("full_sync");
    set_pending_approval_batches(5);
    set_pending_oversized_meta_batches(3);
    record_oversized_meta_skipped("full", "cloud");
    record_oversized_meta_action("approved");
    record_circuit_breaker_trigger("incremental", "ratio_threshold");

    let snap = handle.render();
    assert_help_and_type(&snap, "strmflow_gdrive_api_calls_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_gdrive_api_call_duration_seconds",
        "histogram",
    );
    assert_help_and_type(&snap, "strmflow_gdrive_rate_slot_wait_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_gdrive_retries_total", "counter");
    assert_help_and_type(&snap, "strmflow_gdrive_pool_errors_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_gdrive_download_size_limit_rejections_total",
        "counter",
    );
    assert_help_and_type(&snap, "strmflow_sync_runs_total", "counter");
    assert_help_and_type(&snap, "strmflow_sync_duration_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_sync_incremental_overflow_total", "counter");
    assert_help_and_type(&snap, "strmflow_workflow_runs_total", "counter");
    assert_help_and_type(&snap, "strmflow_workflow_duration_seconds", "histogram");
    assert_help_and_type(&snap, "strmflow_active_jobs", "gauge");
    assert_help_and_type(&snap, "strmflow_pending_approval_batches", "gauge");
    assert_help_and_type(&snap, "strmflow_pending_oversized_meta_batches", "gauge");
    assert_help_and_type(&snap, "strmflow_oversized_meta_skipped_total", "counter");
    assert_help_and_type(&snap, "strmflow_oversized_meta_actions_total", "counter");
    assert_help_and_type(&snap, "strmflow_circuit_breaker_triggers_total", "counter");

    assert_eq!(
        metric_value(
            &snap,
            "strmflow_sync_duration_seconds_count",
            &[("mode", "full_tree")]
        ),
        Some(4.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_sync_duration_seconds_sum",
            &[("mode", "full_tree")]
        ),
        Some(2.5)
    );
    for status in ["success", "partial", "failed", "cancelled"] {
        assert_eq!(
            metric_value(&snap, "strmflow_workflow_runs_total", &[("status", status)]),
            Some(1.0)
        );
    }
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_workflow_runs_total",
            &[("status", "other")]
        ),
        Some(2.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_workflow_duration_seconds_sum",
            &[("status", "other")]
        ),
        Some(0.0)
    );
    assert!(!snap.contains("unknown_status_xyz"));
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_circuit_breaker_triggers_total",
            &[("mode", "incremental"), ("reason", "ratio_threshold")]
        ),
        Some(1.0)
    );
}

fn verify_updater_and_archive_edge_cases(handle: &PrometheusHandle) {
    record_updater_check(
        updater_channel_label("  DEV "),
        "up_to_date",
        Duration::from_millis(18),
    );
    record_updater_check("nightly-custom", "error", Duration::from_millis(5));
    record_updater_apply("native_binary", "started", Duration::from_millis(90));
    record_updater_restart_lease_expiration();

    // Zero byte increments must be no-ops.
    record_archive_download_bytes("tar_zero", 0);
    let before_zero = handle.render();
    assert_eq!(
        metric_value(
            &before_zero,
            "strmflow_archive_download_bytes_total",
            &[("format", "tar_zero")]
        ),
        None
    );

    inc_archive_downloads_active("raw");
    dec_archive_downloads_active("raw");
    record_archive_download_finished("raw", "range", "completed", Duration::from_millis(10));

    // Explicit finish() must record "completed" once and never emit "error" on drop.
    {
        let guard = ArchiveDownloadGuard::new("zip_ok", "full");
        let tracker = guard.byte_tracker();
        tracker.add(0);
        tracker.add(512);
        tracker.add(1024);
        assert_eq!(
            metric_value(
                &handle.render(),
                "strmflow_archive_downloads_active",
                &[("format", "zip_ok")]
            ),
            Some(1.0)
        );
        let (total, _elapsed) = guard.finish("completed");
        assert_eq!(total, 1536);
    }

    // Dropping without finish() must record "error" once and return active gauge to 0.
    {
        let guard = ArchiveDownloadGuard::new("zip_drop", "range");
        guard.byte_tracker().add(256);
    }

    let snap = handle.render();
    assert_help_and_type(&snap, "strmflow_updater_checks_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_updater_check_duration_seconds",
        "histogram",
    );
    assert_help_and_type(&snap, "strmflow_updater_applies_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_updater_apply_duration_seconds",
        "histogram",
    );
    assert_help_and_type(&snap, "strmflow_archive_downloads_active", "gauge");
    assert_help_and_type(&snap, "strmflow_archive_downloads_total", "counter");
    assert_help_and_type(&snap, "strmflow_archive_download_bytes_total", "counter");
    assert_help_and_type(
        &snap,
        "strmflow_archive_download_duration_seconds",
        "histogram",
    );

    assert_eq!(
        metric_value(
            &snap,
            "strmflow_updater_checks_total",
            &[("channel", "dev"), ("outcome", "up_to_date")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_updater_checks_total",
            &[("channel", "stable"), ("outcome", "error")]
        ),
        Some(1.0)
    );
    assert!(!snap.contains("nightly-custom"));
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_updater_restart_lease_expirations_total",
            &[]
        ),
        Some(1.0)
    );

    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_downloads_active",
            &[("format", "zip_ok")]
        ),
        Some(0.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_downloads_total",
            &[
                ("format", "zip_ok"),
                ("mode", "full"),
                ("outcome", "completed")
            ]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_downloads_total",
            &[("format", "zip_ok"), ("mode", "full"), ("outcome", "error")]
        ),
        None
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_download_bytes_total",
            &[("format", "zip_ok")]
        ),
        Some(1536.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_downloads_active",
            &[("format", "zip_drop")]
        ),
        Some(0.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_archive_downloads_total",
            &[
                ("format", "zip_drop"),
                ("mode", "range"),
                ("outcome", "error")
            ]
        ),
        Some(1.0)
    );
}

async fn verify_background_metrics_and_non_string_panics(handle: &PrometheusHandle) {
    let sink = RecordingPanicSink::default();

    record_background_task_panic("direct_pool");
    record_background_error("watcher", "poll_timeout");
    record_watch_renewal("renewed");

    // Non-string panic payload must still be counted and forwarded with fallback text.
    let non_str_err = tokio::spawn(async {
        std::panic::panic_any(404_u32);
    })
    .await
    .expect_err("task must panic");
    assert!(record_join_error("edge_pool", non_str_err, Some(&sink)));

    // Ok(()) and cooperative abort must not increment panic metrics.
    assert!(!record_join_result("edge_pool", Ok(()), Some(&sink)));
    let aborted = tokio::spawn(async {
        std::future::pending::<()>().await;
    });
    aborted.abort();
    assert!(!record_join_result("edge_pool", aborted.await, Some(&sink)));

    let mut set = tokio::task::JoinSet::new();
    set.spawn(async {
        let id = 7;
        panic!("joinset string panic {id}");
    });
    assert!(drain_join_set(&mut set, Duration::from_secs(2), "edge_pool", Some(&sink)).await);
    assert_eq!(
        reap_join_set_finished(&mut set, "edge_pool", Some(&sink)),
        0
    );

    let snap = handle.render();
    assert_help_and_type(&snap, "strmflow_background_task_panics_total", "counter");
    assert_help_and_type(&snap, "strmflow_background_errors_total", "counter");
    assert_help_and_type(&snap, "strmflow_watch_renewals_total", "counter");

    assert_eq!(
        metric_value(
            &snap,
            "strmflow_background_task_panics_total",
            &[("pool", "direct_pool")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_background_task_panics_total",
            &[("pool", "edge_pool")]
        ),
        Some(2.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_background_errors_total",
            &[("component", "watcher"), ("kind", "poll_timeout")]
        ),
        Some(1.0)
    );
    assert_eq!(
        metric_value(
            &snap,
            "strmflow_watch_renewals_total",
            &[("outcome", "renewed")]
        ),
        Some(1.0)
    );
    assert_eq!(
        sink.snapshot(),
        vec![
            ("edge_pool", "non-string panic payload".to_string()),
            ("edge_pool", "joinset string panic 7".to_string()),
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_metrics_subsystem_edge_cases_and_prometheus_exposition() {
    let handle = verify_concurrent_recorder_install_and_zero_initialized_counters();
    verify_http_delivery_and_label_escaping(&handle);
    verify_storage_process_and_table_sanitization(&handle);
    verify_sync_gdrive_and_duration_clamping(&handle);
    verify_updater_and_archive_edge_cases(&handle);
    verify_background_metrics_and_non_string_panics(&handle).await;
}
