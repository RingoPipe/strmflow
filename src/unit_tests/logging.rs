use super::*;
use axum::{routing::get, Router};
use chrono::TimeZone;
use tower::ServiceExt;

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

    // Limit each file to 40 bytes so each 25-byte line forces rotation on the next write.
    for i in 1..=5 {
        write_log_entry_buffered(
            &mut state,
            &LogWriteEntry {
                log_dir: log_dir.clone(),
                date: "2026-03-15".to_string(),
                line: format!("log-entry-number-{:02}-payload", i),
                max_size_bytes: 40,
            },
        );
    }
    flush_and_drop_log_writer(&mut state);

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
        tx,
        handle: Arc::new(Mutex::new(None)),
        dropped_events: Arc::new(AtomicU64::new(0)),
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
        tx,
        handle: Arc::new(Mutex::new(Some(worker_handle))),
        dropped_events: Arc::new(AtomicU64::new(0)),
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
