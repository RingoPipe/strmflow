use super::*;
use crate::models::LoggingConfig;
use axum::{routing::get, Router};
use chrono::{Local, NaiveDate, TimeZone, Utc};
use parking_lot::Mutex;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tower::ServiceExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::EnvFilter;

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
    let tracker = DiskLogErrorTracker::new(Arc::new(AtomicU64::new(0)), DISK_LOG_WARN_INTERVAL);

    // Limit each file to 40 bytes so each 25-byte line forces rotation on the next write.
    for i in 1..=5 {
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-03-15".to_string(),
                line: format!("log-entry-number-{:02}-payload", i),
                max_size_bytes: 40,
            },
            &tracker,
        );
    }
    flush_and_drop_log_writer(&mut state, &tracker);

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
        inner: Arc::new(AsyncLogWriterInner {
            tx: Some(tx),
            handle: Mutex::new(None),
            dropped_events: AtomicU64::new(0),
            write_errors: Arc::new(AtomicU64::new(0)),
        }),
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

#[tokio::test]
async fn test_async_log_writer_shutdown_bounds_blocked_worker_join() {
    let (tx, mut rx) = mpsc::channel(4);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

    // Simulate a worker that acknowledges Shutdown (or stalls on final flush) and blocks before exit.
    let worker_handle = std::thread::Builder::new()
        .name("test-stalled-log-writer".into())
        .spawn(move || {
            if let Some(LogWriterCommand::Shutdown(ack)) = rx.blocking_recv() {
                let _ = ack.send(());
            }
            let _ = release_rx.recv();
        })
        .unwrap();

    let writer = AsyncLogWriter {
        inner: Arc::new(AsyncLogWriterInner {
            tx: Some(tx),
            handle: Mutex::new(Some(worker_handle)),
            dropped_events: AtomicU64::new(0),
            write_errors: Arc::new(AtomicU64::new(0)),
        }),
    };

    let buf = SharedBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(tracing_subscriber::fmt::layer().with_writer(buf.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    let started = std::time::Instant::now();
    let clean = writer
        .shutdown_with_timeout(Duration::from_millis(150))
        .await;
    let elapsed = started.elapsed();

    assert!(
        !clean,
        "shutdown_with_timeout must return false when worker thread join stalls"
    );
    assert!(
        elapsed < Duration::from_secs(1),
        "shutdown_with_timeout must not hang on stalled worker join, took {:?}",
        elapsed
    );
    assert!(
        writer.is_stopped(),
        "worker handle should be taken/detached"
    );

    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("Timed out joining AsyncLogWriter worker thread"),
        "expected warning log on stalled worker join, got: {}",
        logs
    );

    // Unblock worker thread so the test exits cleanly.
    let _ = release_tx.send(());
}

#[test]
fn test_async_log_writer_stalled_worker_does_not_hang_runtime_drop() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (tx, mut rx) = mpsc::channel(4);

    // Worker acknowledges Shutdown and then parks forever without being unblocked.
    let worker_handle = std::thread::Builder::new()
        .name("test-permanently-stalled-log-writer".into())
        .spawn(move || {
            if let Some(LogWriterCommand::Shutdown(ack)) = rx.blocking_recv() {
                let _ = ack.send(());
            }
            loop {
                std::thread::park();
            }
        })
        .unwrap();

    let writer = AsyncLogWriter {
        inner: Arc::new(AsyncLogWriterInner {
            tx: Some(tx),
            handle: Mutex::new(Some(worker_handle)),
            dropped_events: AtomicU64::new(0),
            write_errors: Arc::new(AtomicU64::new(0)),
        }),
    };

    let shutdown_started = std::time::Instant::now();
    let clean = rt.block_on(writer.shutdown_with_timeout(Duration::from_millis(150)));
    let shutdown_elapsed = shutdown_started.elapsed();

    assert!(
        !clean,
        "shutdown_with_timeout must return false when worker thread never exits"
    );
    assert!(
        shutdown_elapsed < Duration::from_secs(1),
        "shutdown_with_timeout must stay bounded, took {:?}",
        shutdown_elapsed
    );
    assert!(writer.is_stopped(), "worker handle should be detached");

    // Dropping the runtime directly must not hang because the join runs outside Tokio's blocking pool.
    let drop_started = std::time::Instant::now();
    drop(rt);
    let drop_elapsed = drop_started.elapsed();
    assert!(
        drop_elapsed < Duration::from_secs(1),
        "dropping Tokio runtime must not hang on stalled log worker join, took {:?}",
        drop_elapsed
    );
}

#[tokio::test]
async fn test_http_trace_layer_single_5xx_quiet_probes_and_request_id() {
    use axum::http::StatusCode;

    let app = Router::new()
        .route("/healthz", get(|| async { (StatusCode::OK, "ok") }))
        .route("/readyz", get(|| async { (StatusCode::OK, "ready") }))
        .route(
            "/metrics",
            get(|| async { (StatusCode::OK, "# metrics\n") }),
        )
        .route(
            "/readyz-down",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "unready") }),
        )
        .route(
            "/api/fail",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        )
        .route(
            "/api/bad",
            get(|| async { (StatusCode::BAD_REQUEST, "bad") }),
        )
        .layer(build_http_trace_layer());

    // Verify 500 emits exactly one ERROR event, healthy probes emit zero INFO events,
    // and every response echoes X-Request-Id matching the span request_id.
    let info_buf = SharedBuf::default();
    let info_sub = tracing_subscriber::registry()
        .with(EnvFilter::new("info"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(info_buf.clone()),
        );
    let _info_guard = tracing::subscriber::set_default(info_sub);

    // Healthy /healthz, /readyz, and /metrics emit zero INFO lines and still echo X-Request-Id.
    for probe_path in ["/healthz", "/readyz", "/metrics"] {
        let resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri(probe_path)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let req_id = resp
            .headers()
            .get(&REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok())
            .expect("probe response must include X-Request-Id");
        assert!(
            uuid::Uuid::parse_str(req_id).is_ok(),
            "generated X-Request-Id must be a valid UUID, got {}",
            req_id
        );
    }
    let after_probes = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    assert!(
        after_probes.trim().is_empty(),
        "healthy /healthz, /readyz, and /metrics must emit zero INFO events, got: {}",
        after_probes
    );

    // 500 response emits exactly one ERROR event and preserves valid inbound X-Request-Id.
    let resp_500 = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri("/api/fail")
                .header(&REQUEST_ID_HEADER, "trace-req-500.alpha_1")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_500.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        resp_500
            .headers()
            .get(&REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok()),
        Some("trace-req-500.alpha_1")
    );

    let output_500 = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    let lines_500: Vec<serde_json::Value> = output_500
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines_500.len(),
        1,
        "500 response must emit exactly one ERROR event, got: {}",
        output_500
    );
    assert_eq!(lines_500[0]["level"].as_str(), Some("ERROR"));
    assert_eq!(lines_500[0]["fields"]["status"].as_u64(), Some(500));
    assert_eq!(
        lines_500[0]["span"]["request_id"].as_str(),
        Some("trace-req-500.alpha_1")
    );

    // 400 response with invalid inbound X-Request-Id replaces it with a UUID and logs at WARN.
    info_buf.0.lock().clear();
    let resp_400 = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri("/api/bad")
                .header(&REQUEST_ID_HEADER, "bad id with spaces;drop")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_400.status(), StatusCode::BAD_REQUEST);
    let echoed_400 = resp_400
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .expect("400 response must include sanitized X-Request-Id")
        .to_string();
    assert!(
        uuid::Uuid::parse_str(&echoed_400).is_ok(),
        "invalid inbound X-Request-Id must be replaced with UUID, got {}",
        echoed_400
    );
    let output_400 = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    let lines_400: Vec<serde_json::Value> = output_400
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines_400.len(), 1);
    assert_eq!(lines_400[0]["level"].as_str(), Some("WARN"));
    assert_eq!(
        lines_400[0]["span"]["request_id"].as_str(),
        Some(echoed_400.as_str())
    );

    // 503 on /readyz emits exactly one ERROR event.
    let readyz_503_app = Router::new()
        .route(
            "/readyz",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "unready") }),
        )
        .layer(build_http_trace_layer());
    info_buf.0.lock().clear();
    let resp_503 = readyz_503_app
        .oneshot(
            axum::http::Request::builder()
                .uri("/readyz")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_503.status(), StatusCode::SERVICE_UNAVAILABLE);
    let echoed_503 = resp_503
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    let output_503 = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    let lines_503: Vec<serde_json::Value> = output_503
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines_503.len(),
        1,
        "503 on /readyz must emit exactly one ERROR event, got: {}",
        output_503
    );
    assert_eq!(lines_503[0]["level"].as_str(), Some("ERROR"));
    assert_eq!(lines_503[0]["fields"]["status"].as_u64(), Some(503));
    assert_eq!(
        lines_503[0]["span"]["request_id"].as_str(),
        Some(echoed_503.as_str())
    );

    // 401 on /metrics emits exactly one WARN event and echoes X-Request-Id.
    let metrics_401_app = Router::new()
        .route(
            "/metrics",
            get(|| async { (StatusCode::UNAUTHORIZED, "unauthorized") }),
        )
        .layer(build_http_trace_layer());
    info_buf.0.lock().clear();
    let resp_metrics_401 = metrics_401_app
        .oneshot(
            axum::http::Request::builder()
                .uri("/metrics")
                .header(&REQUEST_ID_HEADER, "metrics-401-id")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_metrics_401.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        resp_metrics_401
            .headers()
            .get(&REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok()),
        Some("metrics-401-id")
    );
    let output_metrics_401 = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    let lines_metrics_401: Vec<serde_json::Value> = output_metrics_401
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines_metrics_401.len(),
        1,
        "401 on /metrics must emit exactly one WARN event, got: {}",
        output_metrics_401
    );
    assert_eq!(lines_metrics_401[0]["level"].as_str(), Some("WARN"));
    assert_eq!(lines_metrics_401[0]["fields"]["status"].as_u64(), Some(401));
    assert_eq!(
        lines_metrics_401[0]["span"]["path"].as_str(),
        Some("/metrics")
    );
    assert_eq!(
        lines_metrics_401[0]["span"]["request_id"].as_str(),
        Some("metrics-401-id")
    );

    // 503 on /metrics emits exactly one ERROR event and echoes X-Request-Id.
    let metrics_503_app = Router::new()
        .route(
            "/metrics",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "unavailable") }),
        )
        .layer(build_http_trace_layer());
    info_buf.0.lock().clear();
    let resp_metrics_503 = metrics_503_app
        .oneshot(
            axum::http::Request::builder()
                .uri("/metrics")
                .header(&REQUEST_ID_HEADER, "metrics-503-id")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_metrics_503.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        resp_metrics_503
            .headers()
            .get(&REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok()),
        Some("metrics-503-id")
    );
    let output_metrics_503 = String::from_utf8(info_buf.0.lock().clone()).unwrap();
    let lines_metrics_503: Vec<serde_json::Value> = output_metrics_503
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines_metrics_503.len(),
        1,
        "503 on /metrics must emit exactly one ERROR event, got: {}",
        output_metrics_503
    );
    assert_eq!(lines_metrics_503[0]["level"].as_str(), Some("ERROR"));
    assert_eq!(lines_metrics_503[0]["fields"]["status"].as_u64(), Some(503));
    assert_eq!(
        lines_metrics_503[0]["span"]["path"].as_str(),
        Some("/metrics")
    );
    assert_eq!(
        lines_metrics_503[0]["span"]["request_id"].as_str(),
        Some("metrics-503-id")
    );
    drop(_info_guard);

    // At DEBUG level, healthy /healthz and /metrics emit DEBUG events with request_id.
    let debug_buf = SharedBuf::default();
    let debug_sub = tracing_subscriber::registry()
        .with(EnvFilter::new("debug"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(debug_buf.clone()),
        );
    let _debug_guard = tracing::subscriber::set_default(debug_sub);
    let resp_health_dbg = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri("/healthz")
                .header(&REQUEST_ID_HEADER, "probe-debug-id")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_health_dbg.status(), StatusCode::OK);
    let output_dbg = String::from_utf8(debug_buf.0.lock().clone()).unwrap();
    let lines_dbg: Vec<serde_json::Value> = output_dbg
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines_dbg.len(), 1);
    assert_eq!(lines_dbg[0]["level"].as_str(), Some("DEBUG"));
    assert_eq!(
        lines_dbg[0]["span"]["request_id"].as_str(),
        Some("probe-debug-id")
    );

    debug_buf.0.lock().clear();
    let resp_metrics_dbg = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/metrics")
                .header(&REQUEST_ID_HEADER, "metrics-debug-id")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_metrics_dbg.status(), StatusCode::OK);
    assert_eq!(
        resp_metrics_dbg
            .headers()
            .get(&REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok()),
        Some("metrics-debug-id")
    );
    let output_metrics_dbg = String::from_utf8(debug_buf.0.lock().clone()).unwrap();
    let lines_metrics_dbg: Vec<serde_json::Value> = output_metrics_dbg
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines_metrics_dbg.len(), 1);
    assert_eq!(lines_metrics_dbg[0]["level"].as_str(), Some("DEBUG"));
    assert_eq!(lines_metrics_dbg[0]["fields"]["status"].as_u64(), Some(200));
    assert_eq!(
        lines_metrics_dbg[0]["span"]["path"].as_str(),
        Some("/metrics")
    );
    assert_eq!(
        lines_metrics_dbg[0]["span"]["request_id"].as_str(),
        Some("metrics-debug-id")
    );
}

#[test]
fn test_disk_log_error_tracker_counts_and_rate_limits_io_failures() {
    struct FailingWriter {
        fail_write: bool,
        fail_flush: bool,
    }

    impl std::io::Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.fail_write {
                Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "simulated write failure",
                ))
            } else {
                Ok(buf.len())
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            if self.fail_flush {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated flush failure",
                ))
            } else {
                Ok(())
            }
        }
    }

    let buf = SharedBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let counter = Arc::new(AtomicU64::new(0));
    let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), Duration::from_secs(60));
    let tmp = tempfile::tempdir().unwrap();

    // Trigger create_dir_all failure by pointing log_dir at an existing regular file.
    let blocking_file = tmp.path().join("not_a_dir");
    std::fs::write(&blocking_file, "blocker").unwrap();
    assert!(open_daily_log_file(&blocking_file, "2026-03-20", &tracker).is_none());
    assert_eq!(counter.load(Ordering::Relaxed), 1);

    // Trigger OpenOptions::open failure by placing a directory at the target log file path.
    let dir_for_open_err = tmp.path().join("open_err_dir");
    std::fs::create_dir_all(dir_for_open_err.join("strmflow-2026-03-20.log")).unwrap();
    assert!(open_daily_log_file(&dir_for_open_err, "2026-03-20", &tracker).is_none());
    assert_eq!(counter.load(Ordering::Relaxed), 2);

    // Trigger writeln! failure using a FailingWriter with small buffer overflow.
    let mut open_write_fail = OpenLogFile {
        log_dir: tmp.path().to_path_buf(),
        date: "2026-03-20".to_string(),
        writer: BufWriter::with_capacity(
            4,
            FailingWriter {
                fail_write: true,
                fail_flush: false,
            },
        ),
        current_size: 0,
    };
    write_line_to_open_log(&mut open_write_fail, "0123456789abcdef", 17, &tracker);
    assert_eq!(counter.load(Ordering::Relaxed), 3);

    // Trigger flush failure using a FailingWriter.
    let mut open_flush_fail = OpenLogFile {
        log_dir: tmp.path().to_path_buf(),
        date: "2026-03-20".to_string(),
        writer: BufWriter::new(FailingWriter {
            fail_write: false,
            fail_flush: true,
        }),
        current_size: 0,
    };
    write_line_to_open_log(&mut open_flush_fail, "buffered-line", 14, &tracker);
    flush_open_log(&mut open_flush_fail, &tracker);
    assert_eq!(counter.load(Ordering::Relaxed), 4);

    // Rate limiting ensures only the first warning was emitted within the 60s window.
    let output = String::from_utf8(buf.0.lock().clone()).unwrap();
    let warn_lines: Vec<serde_json::Value> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        warn_lines.len(),
        1,
        "expected rate-limited single warning for rapid failures, got: {}",
        output
    );
    assert_eq!(warn_lines[0]["level"].as_str(), Some("WARN"));
    assert_eq!(
        warn_lines[0]["fields"]["operation"].as_str(),
        Some("create_dir_all")
    );

    // Verify rename failure during rotation increments counter and emits a warning on a fresh tracker.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let rename_counter = Arc::new(AtomicU64::new(0));
        let rename_tracker =
            DiskLogErrorTracker::new(Arc::clone(&rename_counter), Duration::from_secs(60));
        let ro_dir = tmp.path().join("rename_fail_dir");
        let mut state: Option<OpenLogFile> = None;
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: ro_dir.clone(),
                date: "2026-03-20".to_string(),
                line: "initial-line-payload".to_string(),
                max_size_bytes: 25,
            },
            &rename_tracker,
        );
        assert_eq!(rename_counter.load(Ordering::Relaxed), 0);

        // Remove write permission on directory so rename fails during rotation.
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        buf.0.lock().clear();
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: ro_dir.clone(),
                date: "2026-03-20".to_string(),
                line: "second-line-triggers-rotation".to_string(),
                max_size_bytes: 25,
            },
            &rename_tracker,
        );
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(
            rename_counter.load(Ordering::Relaxed) >= 1,
            "rename failure must increment write_errors"
        );
        let rename_out = String::from_utf8(buf.0.lock().clone()).unwrap();
        assert!(
            rename_out.contains("\"operation\":\"rename\""),
            "expected rename failure warning, got: {}",
            rename_out
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_async_log_writer_final_drop_flushes_joins_and_releases_file_handle() {
    let tmp = tempfile::tempdir().unwrap();
    let log_dir = tmp.path().join("drop_logs");
    let log_file = log_dir.join("strmflow-2026-03-25.log");

    let writer = AsyncLogWriter::spawn(64);
    let clone = writer.clone();
    assert!(writer.try_write(LogWriteEntry {
        log_dir: log_dir.clone(),
        date: "2026-03-25".to_string(),
        line: "first-line-before-drop".to_string(),
        max_size_bytes: 0,
    }));
    // Dropping a non-final clone must keep the writer alive for remaining clones.
    drop(writer);
    assert!(!clone.is_stopped());
    assert!(clone.try_write(LogWriteEntry {
        log_dir: log_dir.clone(),
        date: "2026-03-25".to_string(),
        line: "second-line-before-final-drop".to_string(),
        max_size_bytes: 0,
    }));

    // Dropping the final clone on a Tokio worker thread must flush pending logs,
    // join strmflow-log-writer, and release the file handle without deadlocking.
    drop(clone);

    let content = std::fs::read_to_string(&log_file)
        .expect("final drop of AsyncLogWriter must flush pending logs to disk");
    assert!(content.contains("first-line-before-drop"));
    assert!(content.contains("second-line-before-final-drop"));

    // Removing the log file and directory immediately verifies no open handle remains.
    std::fs::remove_file(&log_file).expect("log file handle must be released on final drop");
    std::fs::remove_dir(&log_dir).expect("log directory must be removable after final drop");

    // Dropping after an explicit shutdown_with_timeout must also be a fast no-op.
    let writer_after_shutdown = AsyncLogWriter::spawn(16);
    assert!(
        writer_after_shutdown
            .shutdown_with_timeout(Duration::from_secs(2))
            .await
    );
    assert!(writer_after_shutdown.is_stopped());
    drop(writer_after_shutdown);
}

#[cfg(unix)]
#[test]
fn test_open_daily_log_file_symlink_refusals_use_error_tracker_and_throttle() {
    use std::os::unix::fs::symlink;

    let buf = SharedBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let tmp = tempfile::tempdir().unwrap();

    // Symlink log_dir refusal increments write_errors on every retry while throttling warnings.
    let real_dir = tmp.path().join("real_logs");
    std::fs::create_dir_all(&real_dir).unwrap();
    let symlink_dir = tmp.path().join("symlink_logs");
    symlink(&real_dir, &symlink_dir).unwrap();

    let dir_counter = Arc::new(AtomicU64::new(0));
    let dir_tracker = DiskLogErrorTracker::new(Arc::clone(&dir_counter), Duration::from_secs(60));
    let mut dir_state: Option<OpenLogFile> = None;
    for i in 0..3 {
        write_log_entry_buffered_with_tracker(
            &mut dir_state,
            &LogWriteEntry {
                log_dir: symlink_dir.clone(),
                date: "2026-03-20".to_string(),
                line: format!("symlink-dir-attempt-{}", i),
                max_size_bytes: 0,
            },
            &dir_tracker,
        );
        assert!(dir_state.is_none());
    }
    assert_eq!(dir_counter.load(Ordering::Relaxed), 3);

    let dir_out = String::from_utf8(buf.0.lock().clone()).unwrap();
    let dir_lines: Vec<serde_json::Value> = dir_out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        dir_lines.len(),
        1,
        "symlink log_dir warnings must be rate-limited to one event, got: {}",
        dir_out
    );
    assert_eq!(dir_lines[0]["level"].as_str(), Some("WARN"));
    assert_eq!(
        dir_lines[0]["fields"]["operation"].as_str(),
        Some("open_symlink_dir")
    );

    // Symlink target log file refusal also tracks errors and rate-limits warnings.
    buf.0.lock().clear();
    let target_dir = tmp.path().join("file_symlink_dir");
    std::fs::create_dir_all(&target_dir).unwrap();
    let outside_file = tmp.path().join("outside.log");
    std::fs::write(&outside_file, "keep-untouched").unwrap();
    let symlink_log = target_dir.join("strmflow-2026-03-20.log");
    symlink(&outside_file, &symlink_log).unwrap();

    let file_counter = Arc::new(AtomicU64::new(0));
    let file_tracker = DiskLogErrorTracker::new(Arc::clone(&file_counter), Duration::from_secs(60));
    let mut file_state: Option<OpenLogFile> = None;
    for i in 0..3 {
        write_log_entry_buffered_with_tracker(
            &mut file_state,
            &LogWriteEntry {
                log_dir: target_dir.clone(),
                date: "2026-03-20".to_string(),
                line: format!("symlink-file-attempt-{}", i),
                max_size_bytes: 0,
            },
            &file_tracker,
        );
        assert!(file_state.is_none());
    }
    assert_eq!(file_counter.load(Ordering::Relaxed), 3);
    assert_eq!(
        std::fs::read_to_string(&outside_file).unwrap(),
        "keep-untouched"
    );

    let file_out = String::from_utf8(buf.0.lock().clone()).unwrap();
    let file_lines: Vec<serde_json::Value> = file_out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        file_lines.len(),
        1,
        "symlink log file warnings must be rate-limited to one event, got: {}",
        file_out
    );
    assert_eq!(file_lines[0]["level"].as_str(), Some("WARN"));
    assert_eq!(
        file_lines[0]["fields"]["operation"].as_str(),
        Some("open_symlink_file")
    );
}

#[cfg(unix)]
#[test]
fn test_cleanup_remove_file_failures_recorded_by_tracker_and_warn_without_tracker() {
    use std::os::unix::fs::PermissionsExt;

    let buf = SharedBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let tmp = tempfile::tempdir().unwrap();
    let ro_dir = tmp.path().join("ro_cleanup_logs");
    std::fs::create_dir_all(&ro_dir).unwrap();

    let expired_log = ro_dir.join("strmflow-2026-03-01.log");
    let recent_log = ro_dir.join("strmflow-2026-03-20.log");
    std::fs::write(&expired_log, "expired").unwrap();
    std::fs::write(&recent_log, "recent").unwrap();

    // Remove write permission on directory so remove_file fails with PermissionDenied.
    std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555)).unwrap();

    let now = Utc.with_ymd_and_hms(2026, 3, 20, 4, 0, 0).unwrap();
    let counter = Arc::new(AtomicU64::new(0));
    let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), Duration::from_secs(60));

    let expired_removed = cleanup_expired_logs_in_dir_with_tracker(&ro_dir, 7, now, Some(&tracker));
    let clear_removed = clear_log_files_in_dir_with_tracker(&ro_dir, Some(&tracker));

    let tracked_out = String::from_utf8(buf.0.lock().clone()).unwrap();

    // Standalone wrappers with tracker = None must warn and return 0 without panicking.
    buf.0.lock().clear();
    let standalone_expired_removed = cleanup_expired_logs_in_dir(&ro_dir, 7, now);
    let standalone_clear_removed = clear_log_files_in_dir(&ro_dir);
    let standalone_out = String::from_utf8(buf.0.lock().clone()).unwrap();

    // Restore write permission before assertions so TempDir cleanup always succeeds.
    std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(expired_removed, 0);
    assert_eq!(clear_removed, 0);
    assert_eq!(counter.load(Ordering::Relaxed), 3);
    assert!(expired_log.exists());
    assert!(recent_log.exists());

    let tracked_lines: Vec<serde_json::Value> = tracked_out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        tracked_lines.len(),
        1,
        "tracked cleanup failures must be rate-limited within the warn window, got: {}",
        tracked_out
    );
    assert_eq!(tracked_lines[0]["level"].as_str(), Some("WARN"));
    assert_eq!(
        tracked_lines[0]["fields"]["operation"].as_str(),
        Some("remove_file")
    );

    assert_eq!(standalone_expired_removed, 0);
    assert_eq!(standalone_clear_removed, 0);
    let standalone_lines: Vec<serde_json::Value> = standalone_out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        standalone_lines.len(),
        3,
        "standalone cleanup calls without tracker must warn on each failed removal, got: {}",
        standalone_out
    );
    for line in &standalone_lines {
        assert_eq!(line["level"].as_str(), Some("WARN"));
        assert_eq!(line["fields"]["operation"].as_str(), Some("remove_file"));
    }
}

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
