mod common;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use common::{MockResponse, TestHarness};
use futures::StreamExt as _;
use metrics_exporter_prometheus::PrometheusHandle;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{
    build_router, ApiState, LoginRateLimiter, ARCHIVE_DOWNLOAD_CONCURRENCY,
    BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
    WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::engine::{
    renew_drive_watch_channel, try_renew_drive_watch_channel, JobControl, WatchRenewalOutcome,
};
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metrics::{
    drain_join_set, install_prometheus_recorder, reap_join_set_finished, record_join_error,
    record_join_result, MetricsRuntimeOverrides,
};
use strmflow::models::{
    CloudStatusRule, DownstreamChangeEvent, DuplicateStrmPolicy, EmbyServerConfig,
    MoviePilotConfig, RealtimeLogEvent, SyncTriggerMode, WeChatChannelConfig,
};
use tokio::sync::Notify;
use tower::ServiceExt as _;

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn parse_counter(snapshot: &str, metric_prefix: &str) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

fn parse_metric_f64(snapshot: &str, metric_name: &str, labels: &[(&str, &str)]) -> f64 {
    for line in snapshot.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((head, val_str)) = line.rsplit_once(' ') else {
            continue;
        };
        if labels.is_empty() {
            if head == metric_name {
                return val_str.parse::<f64>().unwrap_or(0.0);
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
        if labels
            .iter()
            .all(|(k, v)| inner.contains(&format!(r#"{}="{}""#, k, v)))
        {
            return val_str.parse::<f64>().unwrap_or(0.0);
        }
    }
    0.0
}

async fn verify_join_set_panic_metrics(handle: &PrometheusHandle) {
    let h = TestHarness::new().await;
    let sched_key = r#"strmflow_background_task_panics_total{pool="scheduled"}"#;
    let webhook_key = r#"strmflow_background_task_panics_total{pool="webhook"}"#;

    let before_sched = parse_counter(&handle.render(), sched_key);
    let mut sched_tasks = tokio::task::JoinSet::new();
    let done = Arc::new(Notify::new());
    let done_c = Arc::clone(&done);
    sched_tasks.spawn(async move {
        done_c.notify_one();
    });
    sched_tasks.spawn(async {
        panic!("isolated reap panic");
    });
    done.notified().await;

    let mut reaped = 0usize;
    tokio::time::timeout(Duration::from_secs(2), async {
        while !sched_tasks.is_empty() {
            reaped += reap_join_set_finished(&mut sched_tasks, "scheduled", Some(&h.coord));
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("scheduled tasks should finish");

    assert_eq!(reaped, 1);
    assert_eq!(parse_counter(&handle.render(), sched_key), before_sched + 1);

    let before_webhook = parse_counter(&handle.render(), webhook_key);
    let mut webhook_tasks = tokio::task::JoinSet::new();
    webhook_tasks.spawn(async {
        panic!("isolated drain panic");
    });
    assert!(
        drain_join_set(
            &mut webhook_tasks,
            Duration::from_secs(2),
            "webhook",
            Some(&h.coord),
        )
        .await
    );
    let after_webhook = parse_counter(&handle.render(), webhook_key);
    assert_eq!(after_webhook, before_webhook + 1);

    // Cooperative timeout abort must not increment the panic counter.
    let mut stalled = tokio::task::JoinSet::new();
    stalled.spawn(async {
        std::future::pending::<()>().await;
    });
    assert!(
        !drain_join_set(
            &mut stalled,
            Duration::from_millis(50),
            "webhook",
            Some(&h.coord),
        )
        .await
    );
    assert_eq!(parse_counter(&handle.render(), webhook_key), after_webhook);
}

async fn verify_watch_renewal_metrics(handle: &PrometheusHandle) {
    let err_key = r#"strmflow_watch_renewals_total{outcome="error"}"#;
    let ok_key = r#"strmflow_watch_renewals_total{outcome="renewed"}"#;

    let h = TestHarness::new().await;
    h.seed_account("acc_w").await;
    let mut drv = h.seed_drive("drv_w", "acc_w", "tok_1").await;
    drv.watch_channel_id = "ch_old".into();
    drv.watch_resource_id = "res_old".into();
    drv.watch_expiration = Some((Utc::now().timestamp() + 3600) * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let err_0 = parse_counter(&handle.render(), err_key);
    assert!(
        !renew_drive_watch_channel(
            &h.coord,
            "drv_missing",
            "https://public.example.com",
            "/gd-webhook",
            "sec",
        )
        .await
    );
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    // Return non-retryable 400 so register_watch_channel fails without retrying into the mock's default 200.
    h.mock.push_watch(MockResponse::err(
        StatusCode::BAD_REQUEST,
        json!({"error": {"message": "watch failed"}}),
    ));
    assert!(try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);

    let future_exp = (Utc::now().timestamp() + 7 * 24 * 3600) * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_new",
        "expiration": future_exp.to_string(),
    })));
    let ok_0 = parse_counter(&handle.render(), ok_key);
    let outcome = try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .expect("renewal should succeed");
    assert_eq!(outcome, WatchRenewalOutcome::Renewed);
    assert_eq!(parse_counter(&handle.render(), ok_key), ok_0 + 1);

    // Calling again outside the renewal window skips without incrementing either counter.
    let skipped = try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .expect("skip should succeed");
    assert_eq!(skipped, WatchRenewalOutcome::Skipped);
    assert_eq!(parse_counter(&handle.render(), ok_key), ok_0 + 1);
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);
}

async fn verify_incremental_sync_metrics(handle: &PrometheusHandle) {
    let err_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="error"}"#;
    let cancel_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="cancelled"}"#;

    let h = TestHarness::new().await;
    let err_0 = parse_counter(&handle.render(), err_key);
    assert!(h
        .coord
        .run_drive_incremental_sync("missing_drive", "ManualIncremental", false)
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    // Dry-run early failure must not increment production counter.
    assert!(h
        .coord
        .run_drive_incremental_sync("missing_drive", "ManualIncremental", true)
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    // Cancelled before start records outcome="cancelled".
    let ctrl = JobControl::new();
    ctrl.cancel();
    let cancel_0 = parse_counter(&handle.render(), cancel_key);
    assert!(h
        .coord
        .run_drive_incremental_sync_with_control(
            "missing_drive",
            "ManualIncremental",
            false,
            Some(&ctrl),
        )
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), cancel_key), cancel_0 + 1);

    // Mount guard early return records outcome="error".
    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_bad".into(),
        name: "MissingSentinel".into(),
        enabled: true,
        sign_file: h
            .temp_dir
            .path()
            .join("no_such_sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    h.seed_account("acc_inc").await;
    let mut drv = h.seed_drive("drv_inc", "acc_inc", "tok_inc").await;
    drv.total_nodes = 1;
    h.db.upsert_drive(&drv).await.unwrap();
    let mut task = h.seed_task("task_inc", "drv_inc", "/").await;
    task.mount_check_group_id = "mg_bad".into();
    h.db.upsert_task(&task).await.unwrap();

    let reports = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("mount guard returns Ok with error report");
    assert!(!reports.is_empty() && !reports[0].errors.is_empty());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);
}

async fn verify_full_sync_outer_boundary_metrics(handle: &PrometheusHandle) {
    let tree_err_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="error"}"#;
    let tree_cancel_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="cancelled"}"#;
    let tree_ok_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="success"}"#;
    let local_err_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="error"}"#;
    let local_ok_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="success"}"#;

    let h = TestHarness::new().await;
    // Keep mount_dir outside TestHarness data_dir so local-root security validation accepts it.
    let mount_tmp = tempfile::TempDir::new().unwrap();
    let mount_dir = mount_tmp.path().join("mount_full");
    std::fs::create_dir_all(&mount_dir).unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_full_bad".into(),
        name: "MissingFullSentinel".into(),
        enabled: true,
        sign_file: h
            .temp_dir
            .path()
            .join("missing_full_sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    // Pre-cancelled parent_ctrl before get_task records outcome="cancelled" and never "success".
    let cancel_ctrl = JobControl::new();
    cancel_ctrl.cancel();
    let tree_cancel_0 = parse_counter(&handle.render(), tree_cancel_key);
    let tree_ok_0 = parse_counter(&handle.render(), tree_ok_key);
    assert!(h
        .coord
        .run_task_full_sync_with_policy_and_control(
            "missing_task",
            SyncTriggerMode::FullTree,
            false,
            false,
            DuplicateStrmPolicy::Skip,
            Some(&cancel_ctrl),
        )
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_cancel_key),
        tree_cancel_0 + 1
    );
    assert_eq!(parse_counter(&handle.render(), tree_ok_key), tree_ok_0);

    // Missing task in run_task_full_sync_with_policy_and_control records outcome="error".
    let tree_err_0 = parse_counter(&handle.render(), tree_err_key);
    assert!(h
        .coord
        .run_task_full_sync("missing_task", SyncTriggerMode::FullTree, false, false)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_err_key),
        tree_err_0 + 1
    );

    // Dry-run missing task must not increment production counter.
    assert!(h
        .coord
        .run_task_full_sync("missing_task", SyncTriggerMode::FullTree, false, true)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_err_key),
        tree_err_0 + 1
    );

    // Mount guard failure inside run_task_full_sync_core records full_local outcome="error".
    let mut bad_mount_task = h.seed_task("task_bad_mount", "", "/").await;
    bad_mount_task.local_mount_root = mount_dir.to_string_lossy().to_string();
    bad_mount_task.mount_check_group_id = "mg_full_bad".into();
    h.db.upsert_task(&bad_mount_task).await.unwrap();

    let local_err_0 = parse_counter(&handle.render(), local_err_key);
    assert!(h
        .coord
        .run_task_full_sync("task_bad_mount", SyncTriggerMode::FullLocal, false, false)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), local_err_key),
        local_err_0 + 1
    );

    // Successful FullLocal sync through outer entrypoint increments success exactly once.
    let mut ok_task = h.seed_task("task_ok_local", "", "/").await;
    ok_task.local_mount_root = mount_dir.to_string_lossy().to_string();
    h.db.upsert_task(&ok_task).await.unwrap();

    let local_ok_0 = parse_counter(&handle.render(), local_ok_key);
    let stats = h
        .coord
        .run_task_full_sync("task_ok_local", SyncTriggerMode::FullLocal, false, false)
        .await
        .expect("healthy full local sync should succeed");
    assert!(stats.errors.is_empty());
    assert_eq!(
        parse_counter(&handle.render(), local_ok_key),
        local_ok_0 + 1
    );
}

async fn verify_sse_active_clients_and_lagged_dropped_events(handle: &PrometheusHandle) {
    let h = TestHarness::new().await;
    let mut cfg = h.db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "sse-metrics-token".to_string();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_token = "sse-prom-token".to_string();
    cfg.server.metrics_loopback_only = false;
    h.db.save_config(&cfg).await.unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord: h.coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: vec![],
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: handle.clone(),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: h.temp_dir.path().to_path_buf(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(state.clone());

    let scrape_metric = |metric_name: &'static str| {
        let app = app.clone();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("GET")
                        .uri("/metrics")
                        .header(header::AUTHORIZATION, "Bearer sse-prom-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
                .await
                .unwrap();
            let body = String::from_utf8_lossy(&bytes).to_string();
            let value = parse_metric_f64(&body, metric_name, &[]);
            (body, value)
        }
    };

    let (_, clients_before) = scrape_metric("strmflow_sse_active_clients").await;
    let (_, dropped_before) = scrape_metric("strmflow_sse_dropped_events_total").await;

    // Open SSE stream to /api/events
    let sse_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/events")
                .header(header::AUTHORIZATION, "Bearer sse-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    let (body_open, clients_open) = scrape_metric("strmflow_sse_active_clients").await;
    assert!(body_open.contains("# TYPE strmflow_sse_active_clients gauge"));
    assert_eq!(
        clients_open,
        clients_before + 1.0,
        "strmflow_sse_active_clients must increment while /api/events is open"
    );

    // Overflow the 512-slot broadcast channel by sending 525 events without polling the SSE body.
    // The receiver lags by 525 - 512 = 13 events.
    let overflow_total: u64 = 525;
    let expected_skipped: u64 = overflow_total - 512;
    for i in 0..overflow_total {
        let _ = state.coord.log_tx.send(RealtimeLogEvent {
            id: i + 1,
            timestamp: Utc::now(),
            level: "INFO".into(),
            scope: "SseTest".into(),
            message: format!("msg-{}", i),
        });
    }

    // Poll one chunk from the SSE body so BroadcastStream observes RecvError::Lagged(13)
    // and then yields the next live event.
    let mut sse_stream = sse_resp.into_body().into_data_stream();
    let chunk = tokio::time::timeout(Duration::from_secs(2), sse_stream.next())
        .await
        .expect("timed out waiting for SSE chunk after broadcast lag")
        .expect("SSE stream ended unexpectedly")
        .expect("SSE chunk error");
    assert!(!chunk.is_empty());

    let (body_lagged, dropped_after) = scrape_metric("strmflow_sse_dropped_events_total").await;
    assert!(body_lagged.contains("# TYPE strmflow_sse_dropped_events_total counter"));
    assert_eq!(
        dropped_after,
        dropped_before + expected_skipped as f64,
        "strmflow_sse_dropped_events_total must increase by exact lagged count"
    );

    // Drop the SSE response stream to simulate client disconnect -> RAII guard must decrement gauge.
    drop(sse_stream);

    let (_, clients_after) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(
        clients_after, clients_before,
        "strmflow_sse_active_clients must return to baseline after disconnect"
    );

    // Also verify server shutdown (take_until) ends the SSE stream and decrements the gauge.
    let sse_resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/events")
                .header(header::AUTHORIZATION, "Bearer sse-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp2.status(), StatusCode::OK);
    let (_, clients_open2) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(clients_open2, clients_before + 1.0);

    let _ = shutdown_tx.send(true);
    let mut sse_stream2 = sse_resp2.into_body().into_data_stream();
    let ended = tokio::time::timeout(Duration::from_secs(2), sse_stream2.next())
        .await
        .expect("SSE stream should terminate promptly on shutdown");
    assert!(ended.is_none());
    drop(sse_stream2);

    let (_, clients_after_shutdown) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(
        clients_after_shutdown, clients_before,
        "strmflow_sse_active_clients must return to baseline after shutdown"
    );

    state.coord.shutdown_log_writer().await;
}

async fn verify_wechat_app_error_without_success_increment(handle: &PrometheusHandle) {
    let app = Router::new().route(
        "/cgi-bin/webhook/send",
        post(|| async { Json(json!({ "errcode": 93000, "errmsg": "invalid webhook" })) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let app_err_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "wechat"), ("outcome", "app_error")],
    );
    let app_err_hist_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "wechat"), ("outcome", "app_error")],
    );
    let ok_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "wechat"), ("outcome", "success")],
    );
    let ok_hist_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "wechat"), ("outcome", "success")],
    );

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "bot-key".into(),
        proxy_url: base_url,
        ..Default::default()
    };
    assert!(dispatcher.send_wechat(&wc, "hello").await.is_err());

    let snap_after = handle.render();
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "wechat"), ("outcome", "app_error")],
        ),
        app_err_before + 1.0,
        "WeChat HTTP 200 with errcode != 0 must increment app_error exactly once"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "wechat"), ("outcome", "app_error")],
        ),
        app_err_hist_before + 1.0,
        "WeChat HTTP 200 with errcode != 0 must record app_error duration exactly once"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "wechat"), ("outcome", "success")],
        ),
        ok_before,
        "WeChat HTTP 200 with errcode != 0 must not be double-counted as success"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "wechat"), ("outcome", "success")],
        ),
        ok_hist_before,
        "WeChat HTTP 200 with errcode != 0 must not record success duration"
    );
}

async fn verify_moviepilot_app_error_without_success_increment(handle: &PrometheusHandle) {
    let app = Router::new()
        .route(
            "/false/api/v1/system/env",
            get(|| async { Json(json!({ "success": false, "message": "denied" })) }),
        )
        .route(
            "/invalid/api/v1/system/env",
            get(|| async { (StatusCode::OK, "not-valid-json") }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let app_err_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "moviepilot"), ("outcome", "app_error")],
    );
    let app_err_hist_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "moviepilot"), ("outcome", "app_error")],
    );
    let ok_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "moviepilot"), ("outcome", "success")],
    );
    let ok_hist_before = parse_metric_f64(
        &snap_before,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "moviepilot"), ("outcome", "success")],
    );

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let cfg_false = MoviePilotConfig {
        enabled: true,
        host: format!("{}/false", base_url),
        api_key: "secret-key".into(),
        timeout_seconds: 5,
        ..Default::default()
    };
    assert!(dispatcher
        .test_moviepilot_connection(&cfg_false)
        .await
        .is_err());

    let cfg_invalid = MoviePilotConfig {
        enabled: true,
        host: format!("{}/invalid", base_url),
        api_key: "secret-key".into(),
        timeout_seconds: 5,
        ..Default::default()
    };
    assert!(dispatcher
        .test_moviepilot_connection(&cfg_invalid)
        .await
        .is_err());

    let snap_after = handle.render();
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "moviepilot"), ("outcome", "app_error")],
        ),
        app_err_before + 2.0,
        "MoviePilot HTTP 200 with success=false and invalid JSON must increment app_error once each"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "moviepilot"), ("outcome", "app_error")],
        ),
        app_err_hist_before + 2.0,
        "MoviePilot app_error responses must record duration histogram once each"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "moviepilot"), ("outcome", "success")],
        ),
        ok_before,
        "MoviePilot app_error responses must not increment success"
    );
    assert_eq!(
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "moviepilot"), ("outcome", "success")],
        ),
        ok_hist_before,
        "MoviePilot app_error responses must not record success duration"
    );
}

async fn verify_mount_probe_redirect_and_workflow_http_metrics(handle: &PrometheusHandle) {
    let app = Router::new()
        .route("/probe-302", get(|| async { StatusCode::FOUND }))
        .route("/wf-ok", post(|| async { StatusCode::OK }))
        .route("/wf-404", get(|| async { StatusCode::NOT_FOUND }))
        .route(
            "/wf-500",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |target: &str, outcome: &str| {
        parse_metric_f64(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_before = |target: &str, outcome: &str| {
        parse_metric_f64(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    let mount_ok_before = req_before("mount_probe", "success");
    let mount_ok_hist_before = hist_before("mount_probe", "success");
    let mount_app_err_before = req_before("mount_probe", "app_error");
    let mount_blocked_before = req_before("mount_probe", "policy_blocked");
    let wf_ok_before = req_before("workflow_http", "success");
    let wf_4xx_before = req_before("workflow_http", "http_4xx");
    let wf_5xx_before = req_before("workflow_http", "http_5xx");
    let wf_blocked_before = req_before("workflow_http", "policy_blocked");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();

    let probe_rule = CloudStatusRule {
        id: "probe-302".into(),
        name: "Probe302".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: format!("{}/probe-302", base_url),
    };
    dispatcher.check_mount_rule(&probe_rule).await.unwrap();
    assert!(strict_dispatcher
        .check_mount_rule(&probe_rule)
        .await
        .is_err());

    let (st_ok, _) = dispatcher
        .send_workflow_http_request("POST", &format!("{}/wf-ok", base_url), &[], None)
        .await
        .unwrap();
    assert_eq!(st_ok, StatusCode::OK);
    let (st_404, _) = dispatcher
        .send_workflow_http_request("GET", &format!("{}/wf-404", base_url), &[], None)
        .await
        .unwrap();
    assert_eq!(st_404, StatusCode::NOT_FOUND);
    let (st_500, _) = dispatcher
        .send_workflow_http_request("GET", &format!("{}/wf-500", base_url), &[], None)
        .await
        .unwrap();
    assert_eq!(st_500, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(strict_dispatcher
        .send_workflow_http_request("GET", &format!("{}/wf-ok", base_url), &[], None)
        .await
        .is_err());

    let snap_after = handle.render();
    let req_after = |target: &str, outcome: &str| {
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_after = |target: &str, outcome: &str| {
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    assert_eq!(
        req_after("mount_probe", "success"),
        mount_ok_before + 1.0,
        "mount probe HTTP 302 must record outcome=success"
    );
    assert_eq!(
        hist_after("mount_probe", "success"),
        mount_ok_hist_before + 1.0
    );
    assert_eq!(
        req_after("mount_probe", "app_error"),
        mount_app_err_before,
        "mount probe HTTP 302 must not be misclassified as app_error"
    );
    assert_eq!(
        req_after("mount_probe", "policy_blocked"),
        mount_blocked_before + 1.0
    );
    assert_eq!(req_after("workflow_http", "success"), wf_ok_before + 1.0);
    assert_eq!(req_after("workflow_http", "http_4xx"), wf_4xx_before + 1.0);
    assert_eq!(req_after("workflow_http", "http_5xx"), wf_5xx_before + 1.0);
    assert_eq!(
        req_after("workflow_http", "policy_blocked"),
        wf_blocked_before + 1.0
    );
}

async fn verify_emby_deferred_metrics_and_aborted_drop_guard(handle: &PrometheusHandle) {
    let body_reading = Arc::new(Notify::new());
    let body_reading_srv = Arc::clone(&body_reading);
    let app = Router::new()
        .route(
            "/bad-json/emby/System/Info",
            get(|| async { (StatusCode::OK, "not-valid-json") }),
        )
        .route(
            "/img/emby/Items/badtype/Images/Primary",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<html>nope</html>") }),
        )
        .route(
            "/img/emby/Items/empty/Images/Primary",
            get(|| async { ([(header::CONTENT_TYPE, "image/jpeg")], Vec::<u8>::new()) }),
        )
        .route(
            "/img/emby/Items/ok/Images/Primary",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF],
                )
            }),
        )
        .route(
            "/notify/emby/Library/Media/Updated",
            post(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            "/stall/emby/System/Info",
            get(move || {
                let notify = Arc::clone(&body_reading_srv);
                async move {
                    let stream = futures::stream::unfold(0u8, move |stage| {
                        let notify = Arc::clone(&notify);
                        async move {
                            match stage {
                                0 => Some((
                                    Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"{")),
                                    1,
                                )),
                                _ => {
                                    notify.notify_one();
                                    std::future::pending::<()>().await;
                                    None
                                }
                            }
                        }
                    });
                    (StatusCode::OK, Body::from_stream(stream))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |outcome: &str| {
        parse_metric_f64(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", "emby"), ("outcome", outcome)],
        )
    };
    let hist_before = |outcome: &str| {
        parse_metric_f64(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "emby"), ("outcome", outcome)],
        )
    };

    let ok_before = req_before("success");
    let ok_hist_before = hist_before("success");
    let app_err_before = req_before("app_error");
    let app_err_hist_before = hist_before("app_error");
    let aborted_before = req_before("aborted");
    let aborted_hist_before = hist_before("aborted");

    let dispatcher = Arc::new(IntegrationDispatcher::new().unwrap());
    let make_srv = |id: &str, prefix: &str| -> EmbyServerConfig {
        serde_json::from_value(json!({
            "id": id,
            "name": id,
            "enabled": true,
            "host": format!("{}{}", base_url, prefix),
            "api_key": "secret"
        }))
        .unwrap()
    };

    assert!(dispatcher
        .test_emby_server(&make_srv("emby-bad-json", "/bad-json"))
        .await
        .is_err());

    let img_srv = make_srv("emby-img", "/img");
    assert!(dispatcher
        .proxy_emby_poster(&img_srv, "badtype")
        .await
        .is_err());
    assert!(dispatcher
        .proxy_emby_poster(&img_srv, "empty")
        .await
        .is_err());
    assert!(dispatcher.proxy_emby_poster(&img_srv, "ok").await.is_ok());

    let notify_srv = make_srv("emby-notify", "/notify");
    let evs = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/A.mkv".into(),
        local_path: "/strm/Movies/A.strm".into(),
        file_size: 100,
    }];
    let logs = dispatcher
        .notify_emby_changes(&[notify_srv], &evs, &[])
        .await;
    assert_eq!(logs.len(), 1);

    let stall_srv = make_srv("emby-stall", "/stall");
    let disp_bg = Arc::clone(&dispatcher);
    let in_flight = tokio::spawn(async move {
        let _ = disp_bg.test_emby_server(&stall_srv).await;
    });
    tokio::time::timeout(Duration::from_secs(5), body_reading.notified())
        .await
        .expect("stalled Emby body stream should begin reading");
    in_flight.abort();
    let _ = in_flight.await;

    let snap_after = handle.render();
    let req_after = |outcome: &str| {
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "emby"), ("outcome", outcome)],
        )
    };
    let hist_after = |outcome: &str| {
        parse_metric_f64(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "emby"), ("outcome", outcome)],
        )
    };

    assert_eq!(
        req_after("app_error"),
        app_err_before + 3.0,
        "Emby post-2xx invalid JSON, bad Content-Type, and empty image must record app_error once each"
    );
    assert_eq!(hist_after("app_error"), app_err_hist_before + 3.0);
    assert_eq!(
        req_after("success"),
        ok_before + 2.0,
        "Only valid Emby poster and 2xx status-only notify must record success"
    );
    assert_eq!(hist_after("success"), ok_hist_before + 2.0);
    assert_eq!(
        req_after("aborted"),
        aborted_before + 1.0,
        "Cancelling an in-flight Emby body read must emit aborted via PendingMeasurement Drop guard"
    );
    assert_eq!(hist_after("aborted"), aborted_hist_before + 1.0);
}

async fn verify_record_join_error_and_background_pool_metrics(handle: &PrometheusHandle) {
    let h = TestHarness::new().await;
    let dedupe_key = r#"strmflow_background_task_panics_total{pool="dedupe_worker"}"#;
    let meta_key = r#"strmflow_background_task_panics_total{pool="metadata_download"}"#;
    let bg_key = r#"strmflow_background_task_panics_total{pool="background"}"#;

    let before_dedupe = parse_counter(&handle.render(), dedupe_key);
    let before_meta = parse_counter(&handle.render(), meta_key);

    // Typed JoinSet<usize> keeps Ok(usize) payloads intact while routing Err(JoinError) through record_join_error.
    let mut typed_set: tokio::task::JoinSet<usize> = tokio::task::JoinSet::new();
    typed_set.spawn(async { 42usize });
    typed_set.spawn(async {
        panic!("typed worker panic");
    });
    let mut observed_ok = 0usize;
    let mut observed_panics = 0usize;
    while let Some(res) = typed_set.join_next().await {
        match res {
            Ok(v) => observed_ok += v,
            Err(join_err) => {
                if record_join_error("dedupe_worker", join_err, Some(&h.coord)) {
                    observed_panics += 1;
                }
            }
        }
    }
    assert_eq!(observed_ok, 42);
    assert_eq!(observed_panics, 1);
    assert_eq!(
        parse_counter(&handle.render(), dedupe_key),
        before_dedupe + 1
    );

    // Cooperative abort on a typed JoinSet must return false and not increment panic counters.
    let mut abort_set: tokio::task::JoinSet<usize> = tokio::task::JoinSet::new();
    abort_set.spawn(async { std::future::pending::<usize>().await });
    abort_set.abort_all();
    let abort_err = abort_set
        .join_next()
        .await
        .expect("aborted task should yield JoinError")
        .expect_err("aborted task must return Err");
    assert!(!record_join_error("metadata_download", abort_err, None));
    assert_eq!(parse_counter(&handle.render(), meta_key), before_meta);

    // SyncCoordinator::spawn_background_task must reap panics from previously finished tasks.
    let before_bg = parse_counter(&handle.render(), bg_key);
    struct NotifyOnDrop(Arc<Notify>);
    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }
    let unwound = Arc::new(Notify::new());
    let unwound_c = Arc::clone(&unwound);
    assert!(h.coord.spawn_background_task(async move {
        let _guard = NotifyOnDrop(unwound_c);
        panic!("background reap panic");
    }));
    unwound.notified().await;

    tokio::time::timeout(Duration::from_secs(5), async {
        while parse_counter(&handle.render(), bg_key) < before_bg + 1 {
            assert!(h.coord.spawn_background_task(async {}));
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("spawn_background_task should reap panicked task");
    assert_eq!(parse_counter(&handle.render(), bg_key), before_bg + 1);

    // SyncCoordinator::drain_background_tasks must record panics and ignore cooperative aborts.
    assert!(h.coord.spawn_background_task(async {
        panic!("background drain panic");
    }));
    assert!(h.coord.drain_background_tasks(Duration::from_secs(5)).await);
    let after_bg_drain = parse_counter(&handle.render(), bg_key);
    assert_eq!(after_bg_drain, before_bg + 2);

    assert!(h.coord.spawn_background_task(async {
        std::future::pending::<()>().await;
    }));
    assert!(
        !h.coord
            .drain_background_tasks(Duration::from_millis(50))
            .await
    );
    assert_eq!(parse_counter(&handle.render(), bg_key), after_bg_drain);

    h.coord.shutdown_log_writer().await;
}

async fn verify_sync_all_workflow_event_and_scheduler_metrics(handle: &PrometheusHandle) {
    let h = TestHarness::new().await;
    let mut cfg = h.db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "bg-metrics-token".to_string();
    h.db.save_config(&cfg).await.unwrap();

    // Seed a drive referencing a missing account so run_drive_incremental_sync fails immediately.
    h.seed_drive("drv_sync_all_err", "acc_missing", "tok_sync_all")
        .await;

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord: h.coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: vec![],
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: handle.clone(),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: h.temp_dir.path().to_path_buf(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(state);

    let snap_before = handle.render();
    let sync_all_err_before = parse_metric_f64(
        &snap_before,
        "strmflow_background_errors_total",
        &[("component", "sync_all"), ("kind", "drive_sync")],
    );
    let wf_err_before = parse_metric_f64(
        &snap_before,
        "strmflow_background_errors_total",
        &[("component", "workflow_event"), ("kind", "list_workflows")],
    );

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/sync-all-incremental")
                .header(header::AUTHORIZATION, "Bearer bg-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(h.coord.drain_background_tasks(Duration::from_secs(5)).await);

    let sync_all_err_after = parse_metric_f64(
        &handle.render(),
        "strmflow_background_errors_total",
        &[("component", "sync_all"), ("kind", "drive_sync")],
    );
    assert_eq!(sync_all_err_after, sync_all_err_before + 1.0);

    // Drop the workflows table so dispatch_internal_event hits a list_workflows DB error.
    let db_path = h.temp_dir.path().join("strmflow_test.db");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open test sqlite db");
        conn.execute("DROP TABLE workflows", [])
            .expect("drop workflows table");
    }
    strmflow::workflow::dispatch_internal_event(
        h.coord.clone(),
        "sync_completed",
        None,
        None,
        json!({}),
    );
    assert!(h.coord.drain_background_tasks(Duration::from_secs(5)).await);

    let wf_err_after = parse_metric_f64(
        &handle.render(),
        "strmflow_background_errors_total",
        &[("component", "workflow_event"), ("kind", "list_workflows")],
    );
    assert_eq!(wf_err_after, wf_err_before + 1.0);

    // Verify panic vs cooperative abort accounting for sync_all, workflow_event, and scheduler pools.
    for pool in ["sync_all", "workflow_event", "scheduler"] {
        let key = format!(
            r#"strmflow_background_task_panics_total{{pool="{}"}}"#,
            pool
        );
        let before = parse_counter(&handle.render(), &key);

        let panic_res = tokio::spawn(async move {
            panic!("isolated {} panic", pool);
        })
        .await;
        assert!(record_join_result(pool, panic_res, Some(&h.coord)));
        let after_panic = parse_counter(&handle.render(), &key);
        assert_eq!(after_panic, before + 1);

        let stalled = tokio::spawn(async {
            std::future::pending::<()>().await;
        });
        stalled.abort();
        let abort_res = stalled.await;
        assert!(!record_join_result(pool, abort_res, Some(&h.coord)));
        assert_eq!(parse_counter(&handle.render(), &key), after_panic);
    }

    h.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_exact_prometheus_counters_across_background_and_sync_boundaries() {
    let handle = install_prometheus_recorder().expect("install prometheus recorder");

    verify_join_set_panic_metrics(&handle).await;
    verify_record_join_error_and_background_pool_metrics(&handle).await;
    verify_sync_all_workflow_event_and_scheduler_metrics(&handle).await;
    verify_watch_renewal_metrics(&handle).await;
    verify_incremental_sync_metrics(&handle).await;
    verify_full_sync_outer_boundary_metrics(&handle).await;
    verify_sse_active_clients_and_lagged_dropped_events(&handle).await;
    verify_wechat_app_error_without_success_increment(&handle).await;
    verify_moviepilot_app_error_without_success_increment(&handle).await;
    verify_mount_probe_redirect_and_workflow_http_metrics(&handle).await;
    verify_emby_deferred_metrics_and_aborted_drop_guard(&handle).await;
}
