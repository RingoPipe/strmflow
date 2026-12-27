use super::*;
use crate::models::LoggingConfig;
use axum::{routing::get, Router};
use chrono::{Local, NaiveDate, TimeZone, Utc};
use parking_lot::Mutex;
use std::io::{BufWriter, Write};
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
        log_dir: std::env::temp_dir(),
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
        .with(EnvFilter::new("debug"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );

    let app = Router::new()
        .route("/api/test", get(|| async { "ok" }).post(|| async { "ok" }))
        .route("/gd-webhook", get(|| async { "ok" }))
        .layer(build_http_trace_layer());

    let _guard = tracing::subscriber::set_default(subscriber);

    let req = axum::http::Request::builder()
        .method("GET")
        .uri("/api/test?token=super_secret_query&code=oauth_secret_code")
        .header("authorization", "Bearer super_secret_bearer")
        .header("proxy-authorization", "Basic super_secret_proxy")
        .header("x-api-key", "super_secret_api_key")
        .header("cookie", "session=super_secret_cookie")
        .header("x-goog-channel-token", "secret_webhook_token")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), axum::http::StatusCode::OK);

    let post_req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/test?api_key=post_secret_key&password=post_secret_pw")
        .header("authorization", "Bearer post_secret_bearer")
        .body(axum::body::Body::empty())
        .unwrap();
    let post_resp = app.clone().oneshot(post_req).await.unwrap();
    assert_eq!(post_resp.status(), axum::http::StatusCode::OK);

    let output = String::from_utf8(buf.0.lock().clone()).unwrap();
    for secret in [
        "super_secret_query",
        "oauth_secret_code",
        "super_secret_bearer",
        "super_secret_proxy",
        "super_secret_api_key",
        "super_secret_cookie",
        "secret_webhook_token",
        "post_secret_key",
        "post_secret_pw",
        "post_secret_bearer",
    ] {
        assert!(
            !output.contains(secret),
            "secret '{}' leaked in trace output: {}",
            secret,
            output
        );
    }

    let lines: Vec<serde_json::Value> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("trace line must be valid JSON"))
        .collect();
    assert!(lines.len() >= 2, "expected at least two JSON trace lines");
    let first = &lines[0];
    assert!(first.get("timestamp").is_some());
    assert_eq!(first["level"].as_str(), Some("DEBUG"));
    assert!(first.get("target").is_some());
    assert_eq!(first["fields"]["status"].as_u64(), Some(200));
    assert!(first["fields"]["latency_ms"].as_u64().is_some());
    assert_eq!(first["span"]["method"].as_str(), Some("GET"));
    assert_eq!(first["span"]["path"].as_str(), Some("/api/test"));

    let last = lines.last().unwrap();
    assert_eq!(last["level"].as_str(), Some("INFO"));
    assert_eq!(last["span"]["method"].as_str(), Some("POST"));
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
        elapsed < Duration::from_secs(2),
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
        shutdown_elapsed < Duration::from_secs(2),
        "shutdown_with_timeout must stay bounded, took {:?}",
        shutdown_elapsed
    );
    assert!(writer.is_stopped(), "worker handle should be detached");

    // Dropping the runtime directly must not hang because the join runs outside Tokio's blocking pool.
    let drop_started = std::time::Instant::now();
    drop(rt);
    let drop_elapsed = drop_started.elapsed();
    assert!(
        drop_elapsed < Duration::from_secs(2),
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

    #[test]
    fn test_try_env_filter_from_log_level_case_insensitivity_and_whitespace() {
        for (input, expected) in [
            ("Trace", "trace"),
            ("DeBuG", "debug"),
            ("InFo", "info"),
            ("WaRn", "warn"),
            ("ErRoR", "error"),
            ("OfF", "off"),
            ("  warning  ", "warn"),
        ] {
            assert_eq!(
                try_env_filter_from_log_level(input).unwrap().to_string(),
                expected
            );
        }

        let mixed_upper = try_env_filter_from_log_level("  WARN,strmflow=debug  ")
            .unwrap()
            .to_string();
        assert!(mixed_upper.contains("warn"), "got {}", mixed_upper);
        assert!(
            mixed_upper.contains("strmflow=debug"),
            "got {}",
            mixed_upper
        );

        for invalid in [
            " =debug",
            "strmflow= ",
            "strmflow=debug, ,info",
            "WARN , strmflow=debug",
        ] {
            assert!(
                try_env_filter_from_log_level(invalid).is_err(),
                "expected '{}' to be rejected",
                invalid
            );
        }
    }
}

#[test]
fn test_rotation_boundaries_disabled_exact_fit_oversized_first_and_index_skip() {
    let tmp = tempfile::tempdir().unwrap();
    let log_dir = tmp.path().join("rot_bounds");
    let mut state: Option<OpenLogFile> = None;
    let tracker = DiskLogErrorTracker::new(Arc::new(AtomicU64::new(0)), DISK_LOG_WARN_INTERVAL);

    // max_size_bytes == 0 disables size-based rotation completely.
    for i in 0..5 {
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-04-01".to_string(),
                line: format!("unlimited-line-{}", i),
                max_size_bytes: 0,
            },
            &tracker,
        );
    }
    flush_and_drop_log_writer(&mut state, &tracker);
    assert!(!log_dir.join("strmflow-2026-04-01.1.log").exists());
    let unlimited_content =
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-01.log")).unwrap();
    assert_eq!(unlimited_content.lines().count(), 5);

    // Exact boundary: 5 bytes ("aaaa\n") + 5 bytes ("bbbb\n") == 10 does not rotate;
    // the next 1 byte triggers rotation.
    for (line, expect_r1) in [("aaaa", false), ("bbbb", false), ("c", true)] {
        write_log_entry_buffered_with_tracker(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-04-02".to_string(),
                line: line.to_string(),
                max_size_bytes: 10,
            },
            &tracker,
        );
        assert_eq!(
            log_dir.join("strmflow-2026-04-02.1.log").exists(),
            expect_r1,
            "unexpected rotation state after writing '{}'",
            line
        );
    }
    flush_and_drop_log_writer(&mut state, &tracker);
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-02.1.log")).unwrap(),
        "aaaa\nbbbb\n"
    );
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-02.log")).unwrap(),
        "c\n"
    );

    // First write into a fresh empty file larger than max_size_bytes does not rotate an empty file,
    // and pre-existing .1.log / .2.log indices are skipped on the subsequent rotation.
    std::fs::write(log_dir.join("strmflow-2026-04-03.1.log"), "existing-1\n").unwrap();
    std::fs::write(log_dir.join("strmflow-2026-04-03.2.log"), "existing-2\n").unwrap();
    write_log_entry_buffered_with_tracker(
        &mut state,
        &LogWriteEntry {
            log_dir: log_dir.clone(),
            date: "2026-04-03".to_string(),
            line: "oversized-first-line".to_string(),
            max_size_bytes: 5,
        },
        &tracker,
    );
    assert!(!log_dir.join("strmflow-2026-04-03.3.log").exists());

    write_log_entry_buffered_with_tracker(
        &mut state,
        &LogWriteEntry {
            log_dir: log_dir.clone(),
            date: "2026-04-03".to_string(),
            line: "second".to_string(),
            max_size_bytes: 5,
        },
        &tracker,
    );
    flush_and_drop_log_writer(&mut state, &tracker);
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-03.1.log")).unwrap(),
        "existing-1\n"
    );
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-03.2.log")).unwrap(),
        "existing-2\n"
    );
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-03.3.log")).unwrap(),
        "oversized-first-line\n"
    );
    assert_eq!(
        std::fs::read_to_string(log_dir.join("strmflow-2026-04-03.log")).unwrap(),
        "second\n"
    );
}

#[test]
fn test_buffered_writer_switches_date_and_directory_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let dir_a = tmp.path().join("dir_a");
    let dir_b = tmp.path().join("dir_b");
    let mut state: Option<OpenLogFile> = None;

    write_log_entry_buffered(
        &mut state,
        &LogWriteEntry {
            log_dir: dir_a.clone(),
            date: "2026-04-10".to_string(),
            line: "day-one".to_string(),
            max_size_bytes: 0,
        },
    );
    write_log_entry_buffered(
        &mut state,
        &LogWriteEntry {
            log_dir: dir_a.clone(),
            date: "2026-04-11".to_string(),
            line: "day-two".to_string(),
            max_size_bytes: 0,
        },
    );
    write_log_entry_buffered(
        &mut state,
        &LogWriteEntry {
            log_dir: dir_b.clone(),
            date: "2026-04-11".to_string(),
            line: "other-dir".to_string(),
            max_size_bytes: 0,
        },
    );
    if let Some(open) = state.as_mut() {
        open.flush().unwrap();
    }

    assert_eq!(
        std::fs::read_to_string(dir_a.join("strmflow-2026-04-10.log")).unwrap(),
        "day-one\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir_a.join("strmflow-2026-04-11.log")).unwrap(),
        "day-two\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir_b.join("strmflow-2026-04-11.log")).unwrap(),
        "other-dir\n"
    );
}

#[test]
fn test_disk_log_error_tracker_emits_every_error_with_zero_interval() {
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
    let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), Duration::ZERO);
    let err = std::io::Error::other("simulated error");
    tracker.record_error("write", std::path::Path::new("/tmp/a.log"), &err);
    tracker.record_error("flush", std::path::Path::new("/tmp/a.log"), &err);

    assert_eq!(counter.load(Ordering::Relaxed), 2);
    let output = String::from_utf8(buf.0.lock().clone()).unwrap();
    let lines: Vec<serde_json::Value> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["fields"]["write_errors"].as_u64(), Some(1));
    assert_eq!(lines[1]["fields"]["write_errors"].as_u64(), Some(2));
}

#[test]
fn test_retention_filename_predicates_and_edge_cases() {
    assert!(is_strmflow_log_file("strmflow-2026-03-20.log"));
    assert!(is_strmflow_log_file("strmflow-2026-03-20.1.log"));
    assert!(is_strmflow_log_file("strmflow-.log"));
    assert!(!is_strmflow_log_file("strmflow.log"));
    assert!(!is_strmflow_log_file("strmflow-2026-03-20.log.bak"));
    assert!(!is_strmflow_log_file("other-2026-03-20.log"));
    assert!(!is_strmflow_log_file(""));

    assert_eq!(
        parse_log_file_date("strmflow-2026-03-10.12.log"),
        NaiveDate::from_ymd_opt(2026, 3, 10)
    );
    assert_eq!(
        parse_log_file_date("strmflow-2024-02-29.log"),
        NaiveDate::from_ymd_opt(2024, 2, 29)
    );
    assert_eq!(parse_log_file_date("strmflow-2025-02-29.log"), None);
    assert_eq!(parse_log_file_date("strmflow-2026-02-30.log"), None);
    assert_eq!(parse_log_file_date("strmflow-2026-13-01.log"), None);
    assert_eq!(parse_log_file_date("strmflow-2026.log"), None);
    assert_eq!(parse_log_file_date("2026-03-10.log"), None);

    let tmp = tempfile::tempdir().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 4, 15, 12, 0, 0).unwrap();

    // Missing directory and regular-file paths return 0 without failing.
    assert_eq!(
        cleanup_expired_logs_in_dir(&tmp.path().join("does_not_exist"), 7, now),
        0
    );
    assert_eq!(
        clear_log_files_in_dir(&tmp.path().join("does_not_exist")),
        0
    );
    let regular_file = tmp.path().join("not_a_dir");
    std::fs::write(&regular_file, "x").unwrap();
    assert_eq!(cleanup_expired_logs_in_dir(&regular_file, 7, now), 0);
    assert_eq!(clear_log_files_in_dir(&regular_file), 0);

    // retention_days == 0 deletes yesterday while keeping today and future dates;
    // retention_days == u64::MAX never overflows or deletes.
    let log_dir = tmp.path().join("edge_logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    let yesterday = log_dir.join("strmflow-2026-04-14.log");
    let today = log_dir.join("strmflow-2026-04-15.log");
    let future = log_dir.join("strmflow-2099-01-01.log");
    let custom = log_dir.join("strmflow-custom.log");
    for p in [&yesterday, &today, &future, &custom] {
        std::fs::write(p, "entry\n").unwrap();
    }

    assert_eq!(cleanup_expired_logs_in_dir(&log_dir, u64::MAX, now), 0);
    assert!(yesterday.exists());

    assert_eq!(cleanup_expired_logs_in_dir(&log_dir, 0, now), 1);
    assert!(!yesterday.exists());
    assert!(today.exists());
    assert!(future.exists());
    assert!(custom.exists());

    // clear_log_files_in_dir removes all remaining strmflow-*.log files and preserves others.
    let keep = log_dir.join("keep.txt");
    std::fs::write(&keep, "keep").unwrap();
    assert_eq!(clear_log_files_in_dir(&log_dir), 3);
    assert!(!today.exists());
    assert!(!future.exists());
    assert!(!custom.exists());
    assert!(keep.exists());
}

#[cfg(unix)]
#[test]
fn test_retention_and_clear_skip_symlink_dirs_and_symlink_files() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let real_dir = tmp.path().join("real_logs");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_target = outside_dir.join("important.log");
    std::fs::write(&outside_target, "do-not-delete").unwrap();
    let symlink_file = real_dir.join("strmflow-2020-01-01.log");
    symlink(&outside_target, &symlink_file).unwrap();

    let real_old = real_dir.join("strmflow-2020-01-02.log");
    std::fs::write(&real_old, "old").unwrap();

    let symlink_dir = tmp.path().join("symlink_dir");
    symlink(&real_dir, &symlink_dir).unwrap();

    let now = Utc.with_ymd_and_hms(2026, 4, 15, 0, 0, 0).unwrap();

    // Symlink directory must be ignored completely by both cleanup and clear.
    assert_eq!(cleanup_expired_logs_in_dir(&symlink_dir, 7, now), 0);
    assert_eq!(clear_log_files_in_dir(&symlink_dir), 0);
    assert!(real_old.exists());

    // Real directory deletes only the regular log file and preserves the symlink and its target.
    assert_eq!(cleanup_expired_logs_in_dir(&real_dir, 7, now), 1);
    assert!(!real_old.exists());
    assert!(symlink_file.symlink_metadata().is_ok());
    assert!(outside_target.exists());
    assert_eq!(clear_log_files_in_dir(&real_dir), 0);
    assert!(symlink_file.symlink_metadata().is_ok());
    assert!(outside_target.exists());
}

#[test]
fn test_should_run_log_retention_cleanup_handles_empty_invalid_and_next_minute() {
    let dt1 = Local.with_ymd_and_hms(2026, 4, 15, 4, 0, 5).unwrap();
    let dt2 = Local.with_ymd_and_hms(2026, 4, 15, 4, 1, 5).unwrap();

    let empty_cfg = LoggingConfig {
        cleanup_enabled: true,
        cleanup_cron: "   ".to_string(),
        ..Default::default()
    };
    let mut last_min = None;
    assert!(!should_run_log_retention_cleanup(
        &empty_cfg,
        &dt1,
        &mut last_min
    ));
    assert!(last_min.is_none());

    let invalid_cfg = LoggingConfig {
        cleanup_enabled: true,
        cleanup_cron: "not a cron".to_string(),
        ..Default::default()
    };
    assert!(!should_run_log_retention_cleanup(
        &invalid_cfg,
        &dt1,
        &mut last_min
    ));
    assert!(last_min.is_none());

    let every_min_cfg = LoggingConfig {
        cleanup_enabled: true,
        cleanup_cron: "* * * * *".to_string(),
        ..Default::default()
    };
    assert!(should_run_log_retention_cleanup(
        &every_min_cfg,
        &dt1,
        &mut last_min
    ));
    assert!(should_run_log_retention_cleanup(
        &every_min_cfg,
        &dt2,
        &mut last_min
    ));
}

#[test]
fn test_sanitize_request_id_and_path_boundaries() {
    assert_eq!(sanitize_request_id(""), None);
    let max_valid = "a".repeat(128);
    assert_eq!(sanitize_request_id(&max_valid), Some(max_valid));
    assert_eq!(sanitize_request_id(&"a".repeat(129)), None);

    assert_eq!(
        sanitize_request_id("req_09-AZ.alpha:42"),
        Some("req_09-AZ.alpha:42".to_string())
    );
    for bad in [
        "line1\nline2",
        "line1\r\nline2",
        "with space",
        "path/slash",
        "semi;colon",
        "quote\"char",
        "非ASCII",
    ] {
        assert_eq!(
            sanitize_request_id(bad),
            None,
            "expected '{}' to be rejected",
            bad
        );
    }

    let uri_with_query: axum::http::Uri = "/api/v1/items?token=secret&code=123".parse().unwrap();
    assert_eq!(sanitize_request_path(&uri_with_query), "/api/v1/items");
    let root_uri: axum::http::Uri = "/?secret=1".parse().unwrap();
    assert_eq!(sanitize_request_path(&root_uri), "/");
    let encoded_uri: axum::http::Uri = "/files/my%20movie.nfo?sig=abc".parse().unwrap();
    assert_eq!(sanitize_request_path(&encoded_uri), "/files/my%20movie.nfo");
}

#[tokio::test]
async fn test_async_log_writer_end_to_end_batch_cleanup_clear_and_closed_tx() {
    let tmp = tempfile::tempdir().unwrap();
    let log_dir = tmp.path().join("worker_logs");

    // capacity == 0 is clamped to 1 and still processes writes and control commands.
    let writer = AsyncLogWriter::spawn(0);
    assert_eq!(writer.write_error_count(), 0);
    assert_eq!(writer.dropped_count(), 0);

    // Pre-seed an expired log file alongside today's active file.
    std::fs::create_dir_all(&log_dir).unwrap();
    let expired_file = log_dir.join("strmflow-2020-01-01.log");
    std::fs::write(&expired_file, "ancient\n").unwrap();

    let today = Utc::now().format("%Y-%m-%d").to_string();
    assert!(writer.try_write(LogWriteEntry {
        log_dir: log_dir.clone(),
        date: today.clone(),
        line: "active-entry".to_string(),
        max_size_bytes: 0,
    }));
    writer.flush_and_close().await;

    let active_file = log_dir.join(format!("strmflow-{}.log", today));
    assert!(std::fs::read_to_string(&active_file)
        .unwrap()
        .contains("active-entry"));

    let expired_removed = writer.cleanup_expired(log_dir.clone(), 7).await;
    assert_eq!(expired_removed, 1);
    assert!(!expired_file.exists());
    assert!(active_file.exists());

    let cleared = writer.clear_files(log_dir.clone()).await;
    assert_eq!(cleared, 1);
    assert!(!active_file.exists());

    assert!(writer.shutdown_with_timeout(Duration::from_secs(2)).await);
    assert!(writer.is_stopped());

    // Batch write exceeding LOG_WRITE_BATCH_LIMIT (256) drains all lines cleanly.
    let batch_writer = AsyncLogWriter::spawn(512);
    for i in 0..300 {
        assert!(batch_writer.try_write(LogWriteEntry {
            log_dir: log_dir.clone(),
            date: "2026-04-20".to_string(),
            line: format!("batch-line-{:03}", i),
            max_size_bytes: 0,
        }));
    }
    batch_writer.flush_and_close().await;
    let batch_content = std::fs::read_to_string(log_dir.join("strmflow-2026-04-20.log")).unwrap();
    assert_eq!(batch_content.lines().count(), 300);
    batch_writer.shutdown().await;
    assert!(batch_writer.is_stopped());

    // Writer with tx == None handles all operations gracefully without hanging.
    let detached = AsyncLogWriter {
        inner: Arc::new(AsyncLogWriterInner {
            tx: None,
            handle: Mutex::new(None),
            dropped_events: AtomicU64::new(0),
            write_errors: Arc::new(AtomicU64::new(0)),
        }),
    };
    assert!(!detached.try_write(LogWriteEntry {
        log_dir: log_dir.clone(),
        date: "2026-04-20".to_string(),
        line: "dropped".to_string(),
        max_size_bytes: 0,
    }));
    assert_eq!(detached.dropped_count(), 1);
    detached.flush_and_close().await;
    assert_eq!(detached.clear_files(log_dir.clone()).await, 0);
    assert_eq!(detached.cleanup_expired(log_dir, 7).await, 0);
    assert!(
        detached
            .shutdown_with_timeout(Duration::from_millis(50))
            .await
    );
}

#[tokio::test]
async fn test_async_log_writer_shutdown_times_out_when_ack_never_arrives() {
    let (tx, mut rx) = mpsc::channel(2);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

    // Worker reads Shutdown but never sends the ack until released.
    let worker_handle = std::thread::Builder::new()
        .name("test-no-ack-log-writer".into())
        .spawn(move || {
            let _cmd = rx.blocking_recv();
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

    let clean = writer
        .shutdown_with_timeout(Duration::from_millis(40))
        .await;
    assert!(!clean);
    assert!(writer.is_stopped());
    let _ = release_tx.send(());
}

#[test]
fn test_open_daily_log_file_rejects_unsafe_date_segments_and_records_errors() {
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
    let log_dir = tmp.path().join("confined_logs");
    let counter = Arc::new(AtomicU64::new(0));
    let tracker = DiskLogErrorTracker::new(Arc::clone(&counter), Duration::ZERO);

    let oversized_date = "2".repeat(33);
    let bad_dates = [
        "",
        "../escape",
        r"..\escape",
        "2026/03/20",
        "2026.03.20",
        "2026-03-20\0",
        "2026 03 20",
        oversized_date.as_str(),
    ];

    for bad in bad_dates {
        assert!(
            open_daily_log_file(&log_dir, bad, &tracker).is_none(),
            "unsafe date segment '{}' must be rejected",
            bad
        );
    }

    assert_eq!(counter.load(Ordering::Relaxed), bad_dates.len() as u64);
    assert!(
        !log_dir.exists(),
        "invalid date segments must fail before creating log_dir"
    );

    let output = String::from_utf8(buf.0.lock().clone()).unwrap();
    let lines: Vec<serde_json::Value> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), bad_dates.len());
    for line in &lines {
        assert_eq!(line["level"].as_str(), Some("WARN"));
        assert_eq!(line["fields"]["operation"].as_str(), Some("invalid_date"));
    }
}
