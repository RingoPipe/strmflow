use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use std::sync::Arc;

#[derive(Clone, Default)]
struct TestTracingBuf(Arc<parking_lot::Mutex<Vec<u8>>>);

struct TestTracingWriter(Arc<parking_lot::Mutex<Vec<u8>>>);

impl std::io::Write for TestTracingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TestTracingBuf {
    type Writer = TestTracingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TestTracingWriter(Arc::clone(&self.0))
    }
}

#[tokio::test]
async fn test_internal_err_returns_500_logs_error_with_request_id_and_records_5xx_metrics() {
    use tempfile::TempDir;
    use tower::ServiceExt;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::EnvFilter;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "internal-err-500-token".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Drop sync_history so GET /api/history hits a SQLite query error routed through internal_err.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute("DROP TABLE sync_history", []).unwrap();
    }

    let _metrics_guard = PROMETHEUS_METRICS_TEST_LOCK.lock().await;
    let before_body = state.metrics_handle.render();
    let req_prefix =
        "strmflow_http_requests_total{method=\"GET\",route=\"/api/history\",status_class=\"5xx\"}";
    let dur_prefix =
        "strmflow_http_request_duration_seconds_count{method=\"GET\",route=\"/api/history\",status_class=\"5xx\"}";
    let before_req = parse_prom_metric_value(&before_body, req_prefix).unwrap_or(0.0);
    let before_dur = parse_prom_metric_value(&before_body, dur_prefix).unwrap_or(0.0);

    let buf = TestTracingBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("info"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let req_id = "req-internal-err-500-check";
    let app = build_router(state.clone()).layer(crate::logging::build_http_trace_layer());
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/history")
                .header(header::AUTHORIZATION, "Bearer internal-err-500-token")
                .header("x-request-id", req_id)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = read_json_body(resp).await;
    let err_msg = body["error"]
        .as_str()
        .expect("500 response must include JSON error string");
    assert!(
        err_msg.contains("sync_history"),
        "expected SQLite table error in JSON body, got: {}",
        err_msg
    );

    let after_body = state.metrics_handle.render();
    let after_req = parse_prom_metric_value(&after_body, req_prefix).unwrap_or(0.0);
    let after_dur = parse_prom_metric_value(&after_body, dur_prefix).unwrap_or(0.0);
    assert!(
        after_req >= before_req + 1.0,
        "500 response must increment strmflow_http_requests_total with status_class=5xx (before={}, after={})",
        before_req,
        after_req
    );
    assert!(
        after_dur >= before_dur + 1.0,
        "500 response must record strmflow_http_request_duration_seconds with status_class=5xx (before={}, after={})",
        before_dur,
        after_dur
    );

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    let parsed_lines: Vec<serde_json::Value> = raw_logs
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
        .collect();
    let found_internal_err_log = parsed_lines.iter().any(|entry| {
        entry["level"] == "ERROR"
            && entry["fields"]["message"] == "API internal error"
            && entry["fields"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("sync_history"))
            && entry["span"]["name"] == "http_request"
            && entry["span"]["request_id"] == req_id
    });
    assert!(
        found_internal_err_log,
        "expected ERROR log from internal_err with request_id={} inside http_request span, got: {}",
        req_id, raw_logs
    );
}

#[tokio::test]
async fn test_silent_error_drops_emit_structured_logs() {
    use tempfile::TempDir;
    use tower::ServiceExt;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::EnvFilter;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "silent-drop-log-token".to_string();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-test-1".to_string(),
        name: "TestEmby".to_string(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "secret-key-do-not-log".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute("DROP TABLE sync_history", []).unwrap();
    }

    let buf = TestTracingBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    // Capture the warning emitted inside BlockingDb::get_overview_counts on its blocking thread.
    let sub_for_db = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let counts = state
        .coord
        .db
        .run_blocking(move |db| {
            let _db_guard = tracing::subscriber::set_default(sub_for_db);
            db.get_overview_counts()
        })
        .await
        .unwrap();
    assert_eq!(counts.today_completed_tasks, 0);
    assert_eq!(counts.history_completed_tasks, 0);

    let app = build_router(state.clone());
    let overview_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview?summary=true")
                .header(header::AUTHORIZATION, "Bearer silent-drop-log-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(overview_resp.status(), StatusCode::OK);
    let overview_body = read_json_body(overview_resp).await;
    assert_eq!(overview_body["today_completed_tasks"], 0);
    assert_eq!(overview_body["history_completed_tasks"], 0);

    // Trigger proxy_emby_poster error offline with an invalid item_id.
    let poster_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/emby/poster/emby-test-1/bad.item")
                .header(header::AUTHORIZATION, "Bearer silent-drop-log-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poster_resp.status(), StatusCode::NOT_FOUND);

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        !raw_logs.contains("secret-key-do-not-log"),
        "logs must never leak Emby API key: {}",
        raw_logs
    );
    let parsed_lines: Vec<serde_json::Value> = raw_logs
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
        .collect();
    let found_overview_warn = parsed_lines.iter().any(|entry| {
        entry["level"] == "WARN"
            && entry["fields"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("get_overview_counts failed to count completed runs"))
    });
    assert!(
        found_overview_warn,
        "expected WARN log when get_overview_counts fails to count completed runs, got: {}",
        raw_logs
    );
    let found_poster_warn = parsed_lines.iter().any(|entry| {
        entry["level"] == "WARN"
            && entry["fields"]["server_id"] == "emby-test-1"
            && entry["fields"]["item_id"] == "bad.item"
            && entry["fields"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("proxy_emby_poster failed to fetch poster"))
    });
    assert!(
        found_poster_warn,
        "expected WARN log with server_id and item_id from proxy_emby_poster, got: {}",
        raw_logs
    );
}

#[tokio::test]
async fn test_reclassified_precondition_not_found_and_probe_handlers_avoid_5xx() {
    use tower::ServiceExt;

    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let proxy_task = tokio::spawn(async move {
        while let Ok((stream, _)) = proxy_listener.accept().await {
            drop(stream);
        }
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "reclassify-check-token".into();
    cfg.google.proxy_url = format!("http://{}", proxy_addr);
    cfg.emby_servers.clear();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());
    let auth = "Bearer reclassify-check-token";

    let call = |method: &'static str, uri: &'static str, body: &'static str| {
        let app = app.clone();
        async move {
            let mut builder = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, auth);
            if !body.is_empty() {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
            }
            app.oneshot(builder.body(Body::from(body)).unwrap())
                .await
                .unwrap()
                .status()
        }
    };

    // Active job precondition on system update apply returns 400.
    let job = state
        .coord
        .begin_job("task_sync", "t1", "Task 1", "sync", "running");
    assert_eq!(
        call(
            "POST",
            "/api/system/update/apply",
            r#"{"force_while_busy":false}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    drop(job);

    // Missing drive on pull-tree, sync-incremental, dedupe, and dedupe/start returns 404.
    for (uri, body) in [
        ("/api/drives/missing-drive/pull-tree", ""),
        ("/api/drives/missing-drive/sync-incremental", ""),
        ("/api/drives/missing-drive/dedupe", r#"{"dry_run":false}"#),
        (
            "/api/drives/missing-drive/dedupe/start",
            r#"{"dry_run":false}"#,
        ),
    ] {
        assert_eq!(
            call("POST", uri, body).await,
            StatusCode::NOT_FOUND,
            "uri={}",
            uri
        );
    }

    // Read-only locked drive on dedupe/start and unreachable account probe return 400.
    let ro_acc = GoogleAccount {
        id: "acc-ro-check".into(),
        name: "RO Acc".into(),
        email: "ro@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&ro_acc).await.unwrap();
    let ro_drive = DriveRecord {
        drive_id: "drv-ro-check".into(),
        account_id: ro_acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RO Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    state.coord.db.upsert_drive(&ro_drive).await.unwrap();
    assert_eq!(
        call(
            "POST",
            "/api/drives/drv-ro-check/dedupe/start",
            r#"{"dry_run":false}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call("POST", "/api/accounts/acc-ro-check/discover-drives", "").await,
        StatusCode::BAD_REQUEST
    );

    // FullTree task run with missing drive returns 400.
    let task: SyncTask = serde_json::from_value(serde_json::json!({
        "id": "task-missing-drv",
        "name": "Missing Drive Task",
        "drive_id": "drv-does-not-exist",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "strm_output_dir": tmp.path().join("strm_out").to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "cd2",
        "meta_download_source": "drive_api",
        "conflict_policy": "cloud_overwrite",
        "local_only_policy": "keep_local",
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    state.coord.db.upsert_task(&task).await.unwrap();
    assert_eq!(
        call(
            "POST",
            "/api/tasks/task-missing-drv/run",
            r#"{"mode":"full_tree"}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );

    // Missing pool delete returns 404 and unconfigured Emby force-refresh returns 400.
    assert_eq!(
        call("DELETE", "/api/pools/missing-pool", "").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            "POST",
            "/api/emby/force-refresh",
            r#"{"target_path":"/media/movie.strm"}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );

    proxy_task.abort();
}
