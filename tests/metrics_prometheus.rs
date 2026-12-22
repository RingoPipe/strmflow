use std::time::{Duration, Instant};
use strmflow::gdrive::PoolErrorKind;
use strmflow::metrics::{
    dec_active_job, dec_sqlite_active_readers, http_status_class, inc_active_job,
    inc_sqlite_active_readers, install_prometheus_recorder, normalize_http_method,
    pool_error_kind_label, record_background_error, record_background_task_panic,
    record_gdrive_api_call, record_gdrive_download_size_limit_rejection, record_gdrive_pool_error,
    record_gdrive_rate_slot_wait, record_gdrive_retry, record_http_request,
    record_oversized_meta_action, record_oversized_meta_skipped, record_sqlite_reader_wait,
    record_sqlite_writer_wait, record_sync_incremental_overflow, record_sync_run,
    record_watch_renewal, record_workflow_run, refresh_scrape_gauges, set_pending_approval_batches,
    set_pending_oversized_meta_batches,
};

#[test]
fn test_metrics_label_normalizers() {
    assert_eq!(normalize_http_method("GET"), "GET");
    assert_eq!(normalize_http_method("POST"), "POST");
    assert_eq!(normalize_http_method("PUT"), "PUT");
    assert_eq!(normalize_http_method("PATCH"), "PATCH");
    assert_eq!(normalize_http_method("DELETE"), "DELETE");
    assert_eq!(normalize_http_method("HEAD"), "HEAD");
    assert_eq!(normalize_http_method("OPTIONS"), "OPTIONS");
    assert_eq!(normalize_http_method("PROPFIND"), "OTHER");

    assert_eq!(http_status_class(101), "1xx");
    assert_eq!(http_status_class(200), "2xx");
    assert_eq!(http_status_class(302), "3xx");
    assert_eq!(http_status_class(404), "4xx");
    assert_eq!(http_status_class(503), "5xx");
    assert_eq!(http_status_class(999), "other");

    assert_eq!(
        pool_error_kind_label(PoolErrorKind::RateLimited),
        "rate_limited"
    );
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DailyQuota),
        "daily_quota"
    );
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DownloadQuota),
        "download_quota"
    );
    assert_eq!(pool_error_kind_label(PoolErrorKind::AuthDead), "auth_dead");
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DriveDenied),
        "drive_denied"
    );
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::WriteDenied),
        "write_denied"
    );
    assert_eq!(pool_error_kind_label(PoolErrorKind::NotFound), "not_found");
    assert_eq!(pool_error_kind_label(PoolErrorKind::Transient), "transient");
    assert_eq!(pool_error_kind_label(PoolErrorKind::Fatal), "fatal");
}

#[test]
fn test_metrics_updates_and_prometheus_snapshot_serialization() {
    let handle1 = install_prometheus_recorder().expect("install prometheus recorder");
    // Second call must be idempotent and return a working handle
    let handle2 = install_prometheus_recorder().expect("idempotent prometheus recorder");

    record_http_request(
        normalize_http_method("POST"),
        "/api/test-metrics-route".to_string(),
        http_status_class(201),
        Duration::from_millis(25),
    );
    record_http_request(
        normalize_http_method("POST"),
        "/api/test-metrics-route".to_string(),
        http_status_class(201),
        Duration::from_millis(75),
    );

    record_gdrive_api_call("ok", Duration::from_millis(12));
    record_gdrive_rate_slot_wait(Duration::from_millis(3));
    record_gdrive_retry("GET", "rate_limited");
    record_gdrive_pool_error(PoolErrorKind::RateLimited);
    record_gdrive_download_size_limit_rejection("content_length");
    record_gdrive_download_size_limit_rejection("stream");

    record_sync_run("incremental", "success", 1.25);
    record_sync_incremental_overflow();
    record_oversized_meta_skipped("full", "local_mount");
    record_oversized_meta_skipped("full", "cloud");
    record_oversized_meta_skipped("incremental", "cloud");
    record_oversized_meta_action("enqueued");
    record_oversized_meta_action("approved");
    record_oversized_meta_action("rejected");
    record_oversized_meta_action("muted");
    record_oversized_meta_action("silent_ignored");

    record_workflow_run("success", 0.5);
    record_workflow_run("unexpected_state", -2.0);

    record_background_task_panic("scheduled");
    record_background_error("scheduler", "load_config");
    record_watch_renewal("renewed");
    record_watch_renewal("error");

    inc_active_job("metrics_suite_job");
    inc_active_job("metrics_suite_job");
    dec_active_job("metrics_suite_job");
    set_pending_approval_batches(3);
    set_pending_oversized_meta_batches(2);

    record_sqlite_reader_wait(Duration::from_millis(1));
    inc_sqlite_active_readers();
    inc_sqlite_active_readers();
    dec_sqlite_active_readers();
    record_sqlite_writer_wait(Duration::from_millis(2));

    let started_at = Instant::now()
        .checked_sub(Duration::from_secs(5))
        .unwrap_or_else(Instant::now);
    refresh_scrape_gauges(started_at, 4096);

    let snapshot = handle1.render();
    let snapshot2 = handle2.render();
    assert!(!snapshot.is_empty());
    assert!(snapshot2.contains("strmflow_http_requests_total"));

    // Verify Prometheus HELP/TYPE metadata and exact serialized metric lines
    assert!(snapshot.contains("# TYPE strmflow_http_requests_total counter"));
    assert!(snapshot.contains(
        r#"strmflow_http_requests_total{method="POST",route="/api/test-metrics-route",status_class="2xx"} 2"#
    ));
    assert!(snapshot.contains("# TYPE strmflow_http_request_duration_seconds histogram"));
    assert!(snapshot.contains(
        r#"strmflow_http_request_duration_seconds_count{method="POST",route="/api/test-metrics-route",status_class="2xx"} 2"#
    ));

    assert!(snapshot.contains(r#"strmflow_gdrive_api_calls_total{outcome="ok"} 1"#));
    assert!(snapshot.contains("strmflow_gdrive_rate_slot_wait_seconds_count 1"));
    assert!(
        snapshot.contains(r#"strmflow_gdrive_retries_total{method="GET",reason="rate_limited"} 1"#)
    );
    assert!(snapshot.contains(r#"strmflow_gdrive_pool_errors_total{kind="rate_limited"} 1"#));
    assert!(
        snapshot.contains("# TYPE strmflow_gdrive_download_size_limit_rejections_total counter")
    );
    assert!(snapshot.contains(
        r#"strmflow_gdrive_download_size_limit_rejections_total{stage="content_length"} 1"#
    ));
    assert!(snapshot
        .contains(r#"strmflow_gdrive_download_size_limit_rejections_total{stage="stream"} 1"#));

    assert!(
        snapshot.contains(r#"strmflow_sync_runs_total{mode="incremental",outcome="success"} 1"#)
    );
    assert!(snapshot.contains("strmflow_sync_incremental_overflow_total 1"));
    assert!(snapshot.contains("# TYPE strmflow_oversized_meta_skipped_total counter"));
    assert!(snapshot
        .contains(r#"strmflow_oversized_meta_skipped_total{mode="full",source="local_mount"} 1"#));
    assert!(
        snapshot.contains(r#"strmflow_oversized_meta_skipped_total{mode="full",source="cloud"} 1"#)
    );
    assert!(snapshot
        .contains(r#"strmflow_oversized_meta_skipped_total{mode="incremental",source="cloud"} 1"#));
    assert!(snapshot.contains("# TYPE strmflow_oversized_meta_actions_total counter"));
    assert!(snapshot.contains(r#"strmflow_oversized_meta_actions_total{action="enqueued"} 1"#));
    assert!(snapshot.contains(r#"strmflow_oversized_meta_actions_total{action="approved"} 1"#));
    assert!(snapshot.contains(r#"strmflow_oversized_meta_actions_total{action="rejected"} 1"#));
    assert!(snapshot.contains(r#"strmflow_oversized_meta_actions_total{action="muted"} 1"#));
    assert!(
        snapshot.contains(r#"strmflow_oversized_meta_actions_total{action="silent_ignored"} 1"#)
    );

    assert!(snapshot.contains(r#"strmflow_workflow_runs_total{status="success"} 1"#));
    assert!(snapshot.contains(r#"strmflow_workflow_runs_total{status="other"} 1"#));

    assert!(snapshot.contains("# TYPE strmflow_background_task_panics_total counter"));
    assert!(snapshot.contains(r#"strmflow_background_task_panics_total{pool="scheduled"} 1"#));
    assert!(snapshot.contains("# TYPE strmflow_background_errors_total counter"));
    assert!(snapshot.contains(
        r#"strmflow_background_errors_total{component="scheduler",kind="load_config"} 1"#
    ));
    assert!(snapshot.contains("# TYPE strmflow_watch_renewals_total counter"));
    assert!(snapshot.contains(r#"strmflow_watch_renewals_total{outcome="renewed"} 1"#));
    assert!(snapshot.contains(r#"strmflow_watch_renewals_total{outcome="error"} 1"#));

    assert!(snapshot.contains(r#"strmflow_active_jobs{kind="metrics_suite_job"} 1"#));
    assert!(snapshot.contains("strmflow_pending_approval_batches 3"));
    assert!(snapshot.contains("# TYPE strmflow_pending_oversized_meta_batches gauge"));
    assert!(snapshot.contains("strmflow_pending_oversized_meta_batches 2"));

    assert!(snapshot.contains("strmflow_sqlite_reader_wait_seconds_count 1"));
    assert!(snapshot.contains("strmflow_sqlite_active_readers 1"));
    assert!(snapshot.contains("strmflow_sqlite_writer_wait_seconds_count 1"));
    assert!(snapshot.contains("strmflow_sqlite_wal_size_bytes 4096"));
    assert!(snapshot.contains("strmflow_process_uptime_seconds "));
}
