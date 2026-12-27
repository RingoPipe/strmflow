mod common;

use axum::{
    extract::{Path as AxumPath, State},
    http::{header, HeaderMap, StatusCode as AxumStatusCode},
    response::IntoResponse,
    routing::{get, post},
    Router,
};
use chrono::Utc;
use common::{AbortOnDrop, TestHarness};
use parking_lot::Mutex;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{
    build_router, ApiState, DriveDebounceState, LoginRateLimiter, ARCHIVE_DOWNLOAD_CONCURRENCY,
    BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
    WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::models::{
    hash_password, AlistTarget, AppConfig, CloudStatusRule, EmbyServerConfig, FileManagerRoot,
    RcloneTarget, RealtimeLogEvent, WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy,
    WorkflowNode, WorkflowRunRecord,
};
use tempfile::TempDir;

struct ApiTestServer {
    server_handle: tokio::task::JoinHandle<()>,
    client: Client,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    base_url: String,
    media_root: PathBuf,
    harness: TestHarness,
    _media_dir: TempDir,
}

impl Drop for ApiTestServer {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        self.server_handle.abort();
    }
}

impl ApiTestServer {
    async fn start() -> Self {
        let harness = TestHarness::new().await;
        let media_dir = TempDir::new().expect("create separate media temp dir");
        let media_root = media_dir.path().to_path_buf();

        let webhook_debouncer = Arc::new(Mutex::new(HashMap::new()));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut server_shutdown_rx = shutdown_rx.clone();
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer: Arc::clone(&webhook_debouncer),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![media_root.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: strmflow::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: strmflow::metrics::MetricsRuntimeOverrides::default(),
            import_root: harness.temp_dir.path().to_path_buf(),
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

        let app = build_router(api_state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind api test server");
        let addr = listener.local_addr().expect("local addr");
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = server_shutdown_rx.wait_for(|v| *v).await;
            })
            .await;
        });

        Self {
            server_handle,
            client: Client::new(),
            shutdown_tx,
            webhook_debouncer,
            base_url: format!("http://{}", addr),
            media_root,
            harness,
            _media_dir: media_dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    async fn configure_auth(&self, username: &str, password: &str, api_token: &str) {
        let mut cfg = self.harness.db.load_config().expect("load config");
        cfg.auth.enabled = true;
        cfg.auth.username = username.to_string();
        cfg.auth.password = hash_password(password);
        cfg.auth.api_token = api_token.to_string();
        self.harness
            .db
            .save_config(&cfg)
            .await
            .expect("save auth config");
    }
}

#[tokio::test]
async fn test_sse_events_auth_streaming_and_memory_logs_lifecycle() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-sse-logs-1";
    srv.configure_auth("admin", "SseSecret123!", api_token)
        .await;

    // 1. SSE & memory log endpoints require auth when auth is enabled.
    let unauth_events = srv.client.get(srv.url("/api/events")).send().await.unwrap();
    assert_eq!(unauth_events.status(), StatusCode::UNAUTHORIZED);

    let unauth_logs = srv.client.get(srv.url("/api/logs")).send().await.unwrap();
    assert_eq!(unauth_logs.status(), StatusCode::UNAUTHORIZED);

    let unauth_clear = srv
        .client
        .post(srv.url("/api/logs/clear-mem"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_clear.status(), StatusCode::UNAUTHORIZED);

    // 2. Authenticated SSE stream subscribes and delivers emitted RealtimeLogEvent frames.
    let mut sse_resp = srv
        .client
        .get(srv.url("/api/events"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let ct = sse_resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        ct.starts_with("text/event-stream"),
        "expected text/event-stream content-type, got '{}'",
        ct
    );

    // Emit two distinct log events after the SSE subscription is established.
    srv.harness
        .coord
        .emit_log("INFO", "SseRegression", "sse-frame-alpha");
    srv.harness
        .coord
        .emit_log("WARN", "SseRegression", "sse-frame-beta");

    let mut received: Vec<RealtimeLogEvent> = Vec::new();
    let mut buffer = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while received.len() < 2 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for SSE frames; received {} frames, buffer={:?}",
            received.len(),
            buffer
        );
        let chunk = tokio::time::timeout(remaining, sse_resp.chunk())
            .await
            .expect("SSE chunk timeout")
            .expect("SSE chunk read error")
            .expect("SSE stream ended before receiving both events");
        buffer.push_str(&String::from_utf8_lossy(&chunk));

        // Parse complete SSE frames separated by blank lines (\n\n or \r\n\r\n).
        let normalized = buffer.replace("\r\n", "\n");
        let mut parts: Vec<&str> = normalized.split("\n\n").collect();
        let tail = parts.pop().unwrap_or("").to_string();
        for frame in parts {
            for line in frame.lines() {
                if let Some(payload) = line.strip_prefix("data:") {
                    let trimmed = payload.trim();
                    if !trimmed.is_empty() {
                        let ev: RealtimeLogEvent = serde_json::from_str(trimmed)
                            .expect("SSE data frame must be valid RealtimeLogEvent JSON");
                        if ev.scope == "SseRegression" {
                            received.push(ev);
                        }
                    }
                }
            }
        }
        buffer = tail;
    }

    assert_eq!(received[0].level, "INFO");
    assert_eq!(received[0].message, "sse-frame-alpha");
    assert_eq!(received[1].level, "WARN");
    assert_eq!(received[1].message, "sse-frame-beta");

    // 3. GET /api/logs returns buffered memory logs containing both emitted events.
    let logs_before: Vec<RealtimeLogEvent> = srv
        .client
        .get(srv.url("/api/logs"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        logs_before.iter().any(|l| l.message == "sse-frame-alpha"),
        "buffered logs must contain sse-frame-alpha"
    );
    assert!(
        logs_before.iter().any(|l| l.message == "sse-frame-beta"),
        "buffered logs must contain sse-frame-beta"
    );

    // 4. POST /api/logs/clear-mem empties the in-memory ring buffer.
    let clear_resp: Value = srv
        .client
        .post(srv.url("/api/logs/clear-mem"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(clear_resp["ok"], json!(true));

    let logs_after: Vec<RealtimeLogEvent> = srv
        .client
        .get(srv.url("/api/logs"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        logs_after.is_empty(),
        "GET /api/logs must be empty after /api/logs/clear-mem"
    );

    // 5. Shutdown signal cleanly closes the SSE stream.
    let _ = srv.shutdown_tx.send(true);
    let end = tokio::time::timeout(Duration::from_secs(3), async {
        while let Ok(Some(_)) = sse_resp.chunk().await {}
    })
    .await;
    assert!(end.is_ok(), "SSE stream must terminate cleanly on shutdown");
}

#[tokio::test]
async fn test_config_redaction_origin_binding_and_path_confinement() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-cfg-backup-1";
    srv.configure_auth("admin", "CfgBackupPass123!", api_token)
        .await;

    // Seed secrets across WeChat, custom_notify, Alist, Rclone, and Google proxy.
    let mut seeded = srv.harness.db.load_config().unwrap();
    seeded.google.proxy_url = "http://user1:pass1@proxy.internal:8080".to_string();
    seeded.wechat.proxy_url = "https://qyapi.weixin.qq.com".to_string();
    seeded.wechat.appsecret = "wc-app-secret-1".to_string();
    seeded.wechat.bot_webhook_key = "wc-bot-key-1".to_string();
    seeded.custom_notify.url = "https://notify-a.example.com/send".to_string();
    seeded.custom_notify.headers.insert(
        "Authorization".to_string(),
        "Bearer cn-secret-1".to_string(),
    );
    seeded
        .custom_notify
        .headers
        .insert("X-Env".to_string(), "prod".to_string());
    seeded.alist_targets = vec![AlistTarget {
        id: "al-backup-1".to_string(),
        name: "AlistPrimary".to_string(),
        enabled: true,
        host: "http://alist-a.internal:5244".to_string(),
        token: "alist-tok-secret-1".to_string(),
        timeout_seconds: 30,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }];
    seeded.rclone_targets = vec![RcloneTarget {
        id: "rc-backup-1".to_string(),
        name: "RclonePrimary".to_string(),
        enabled: true,
        host: "http://rclone-a.internal:5572".to_string(),
        endpoint: "/vfs/refresh".to_string(),
        username: "rcadmin".to_string(),
        password: "rclone-pass-secret-1".to_string(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }];
    srv.harness.db.save_config(&seeded).await.unwrap();

    // 1. GET /api/config redacts secrets while keeping non-secret fields intact.
    let exported: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(exported.google.proxy_url, "http://proxy.internal:8080");
    assert!(exported.wechat.appsecret.is_empty());
    assert!(exported.wechat.bot_webhook_key.is_empty());
    assert_eq!(
        exported
            .custom_notify
            .headers
            .get("Authorization")
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        exported
            .custom_notify
            .headers
            .get("X-Env")
            .map(String::as_str),
        Some("prod")
    );
    assert!(exported.alist_targets[0].token.is_empty());
    assert!(exported.rclone_targets[0].password.is_empty());

    // 2. PUT /api/config with unchanged target origins preserves redacted secrets.
    let put_same_origin = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&exported)
        .send()
        .await
        .unwrap();
    assert_eq!(put_same_origin.status(), StatusCode::OK);
    let stored = srv.harness.db.load_config().unwrap();
    assert_eq!(
        stored.google.proxy_url,
        "http://user1:pass1@proxy.internal:8080"
    );
    assert_eq!(stored.wechat.appsecret, "wc-app-secret-1");
    assert_eq!(stored.wechat.bot_webhook_key, "wc-bot-key-1");
    assert_eq!(
        stored
            .custom_notify
            .headers
            .get("Authorization")
            .map(String::as_str),
        Some("Bearer cn-secret-1")
    );
    assert_eq!(stored.alist_targets[0].token, "alist-tok-secret-1");
    assert_eq!(stored.rclone_targets[0].password, "rclone-pass-secret-1");

    // 3. Changing target URL origins clears/drops previously stored secrets instead of leaking them.
    let mut retargeted = exported;
    retargeted.wechat.proxy_url = "https://wechat-evil.example.net".to_string();
    retargeted.custom_notify.url = "https://notify-b.example.net/send".to_string();
    retargeted.alist_targets[0].host = "http://alist-b.internal:5244".to_string();
    retargeted.rclone_targets[0].host = "http://rclone-b.internal:5572".to_string();

    let put_retargeted = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&retargeted)
        .send()
        .await
        .unwrap();
    assert_eq!(put_retargeted.status(), StatusCode::OK);
    let stored_retargeted = srv.harness.db.load_config().unwrap();
    assert!(
        stored_retargeted.wechat.appsecret.is_empty(),
        "changing wechat.proxy_url origin must not preserve appsecret"
    );
    assert!(
        stored_retargeted.wechat.bot_webhook_key.is_empty(),
        "changing wechat.proxy_url origin must not preserve bot_webhook_key"
    );
    assert_eq!(
        stored_retargeted
            .custom_notify
            .headers
            .get("Authorization")
            .map(String::as_str),
        Some(""),
        "changing custom_notify.url origin must not preserve sensitive Authorization header"
    );
    assert_eq!(
        stored_retargeted
            .custom_notify
            .headers
            .get("X-Env")
            .map(String::as_str),
        Some("prod")
    );
    assert!(
        stored_retargeted.alist_targets[0].token.is_empty(),
        "changing alist_targets host origin must not preserve token"
    );
    assert!(
        stored_retargeted.rclone_targets[0].password.is_empty(),
        "changing rclone_targets host origin must not preserve password"
    );

    // 4. PUT /api/config rejects invalid/unconfined `logging.log_dir` paths.
    let outside_dir = TempDir::new().expect("create outside temp dir");
    let baseline: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // 4a. Parent traversal in logging.log_dir -> 400 Bad Request.
    let mut bad_log_traversal = baseline.clone();
    bad_log_traversal.logging.log_dir = format!("{}/../escape_logs", srv.media_root.display());
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_log_traversal)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 4b. Unconfined log_dir outside allowed_local_roots -> 403 Forbidden.
    let mut bad_log_outside = baseline.clone();
    bad_log_outside.logging.log_dir = outside_dir.path().to_string_lossy().to_string();
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_log_outside)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 4c. Data dir as log_dir -> 403 Forbidden.
    let mut bad_log_data_dir = baseline.clone();
    bad_log_data_dir.logging.log_dir = srv
        .harness
        .temp_dir
        .path()
        .join("logs_in_data")
        .to_string_lossy()
        .to_string();
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_log_data_dir)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 4d. Symlink log_dir pointing outside allowed_local_roots -> 403 Forbidden (Unix).
    #[cfg(unix)]
    {
        let symlink_log_dir = srv.media_root.join("symlink_logs");
        std::os::unix::fs::symlink(outside_dir.path(), &symlink_log_dir).unwrap();
        let mut bad_log_symlink = baseline.clone();
        bad_log_symlink.logging.log_dir = symlink_log_dir.to_string_lossy().to_string();
        let resp = srv
            .client
            .put(srv.url("/api/config"))
            .bearer_auth(api_token)
            .json(&bad_log_symlink)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // 4e. Confined log_dir inside media_root -> 200 OK.
    let confined_log_dir = srv.media_root.join("app_logs");
    std::fs::create_dir_all(&confined_log_dir).unwrap();
    let mut good_log_cfg = baseline;
    good_log_cfg.logging.log_dir = confined_log_dir.to_string_lossy().to_string();
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&good_log_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. PUT /api/config rejects invalid/unconfined `mount_checks` paths & URLs.
    let make_rule = |sign_file: String, sign_file_url: String| CloudStatusRule {
        id: "mc-1".to_string(),
        name: "MountProbe".to_string(),
        enabled: true,
        sign_file,
        sign_file_url,
    };

    // 5a. Traversal in sign_file -> 400 Bad Request.
    let mut bad_mc_traversal = good_log_cfg.clone();
    bad_mc_traversal.mount_checks = vec![make_rule(
        format!("{}/../outside.sign", srv.media_root.display()),
        String::new(),
    )];
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_mc_traversal)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 5b. Unconfined sign_file outside allowed_local_roots -> 403 Forbidden.
    let outside_sign = outside_dir.path().join("mount.sign");
    std::fs::write(&outside_sign, b"ok").unwrap();
    let mut bad_mc_outside = good_log_cfg.clone();
    bad_mc_outside.mount_checks = vec![make_rule(
        outside_sign.to_string_lossy().to_string(),
        String::new(),
    )];
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_mc_outside)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 5c. sign_file inside data_dir -> 403 Forbidden.
    let mut bad_mc_data = good_log_cfg.clone();
    bad_mc_data.mount_checks = vec![make_rule(
        srv.harness
            .temp_dir
            .path()
            .join("strmflow_test.db")
            .to_string_lossy()
            .to_string(),
        String::new(),
    )];
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_mc_data)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 5d. Escaping symlink sign_file -> 403 Forbidden (Unix).
    #[cfg(unix)]
    {
        let sym_sign = srv.media_root.join("escape_mount.sign");
        std::os::unix::fs::symlink(&outside_sign, &sym_sign).unwrap();
        let mut bad_mc_symlink = good_log_cfg.clone();
        bad_mc_symlink.mount_checks = vec![make_rule(
            sym_sign.to_string_lossy().to_string(),
            String::new(),
        )];
        let resp = srv
            .client
            .put(srv.url("/api/config"))
            .bearer_auth(api_token)
            .json(&bad_mc_symlink)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // 5e. Non-HTTP scheme in sign_file_url -> 400 Bad Request.
    let mut bad_mc_url = good_log_cfg.clone();
    bad_mc_url.mount_checks = vec![make_rule(String::new(), "file:///etc/passwd".to_string())];
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&bad_mc_url)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 5f. Confined sign_file inside media_root -> 200 OK.
    let valid_sign = srv.media_root.join("mounted.sign");
    std::fs::write(&valid_sign, b"ready").unwrap();
    let mut good_mc = good_log_cfg;
    good_mc.mount_checks = vec![make_rule(
        valid_sign.to_string_lossy().to_string(),
        String::new(),
    )];
    let resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&good_mc)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_workflow_webhook_async_and_http_request_header_redaction() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-wf-headers-1";
    srv.configure_auth("admin", "WfPass123!", api_token).await;

    // Local stub server to capture outbound workflow http_request calls and headers.
    type CapturedHeaders = Arc<Mutex<Vec<HashMap<String, String>>>>;
    let captured_headers: CapturedHeaders = Arc::new(Mutex::new(Vec::new()));
    let stub_state = Arc::clone(&captured_headers);
    let stub_app = Router::new()
        .route(
            "/hook",
            post(
                |State(st): State<CapturedHeaders>, headers: HeaderMap| async move {
                    let mut map = HashMap::new();
                    for (k, v) in &headers {
                        if let Ok(val) = v.to_str() {
                            map.insert(k.as_str().to_ascii_lowercase(), val.to_string());
                        }
                    }
                    st.lock().push(map);
                    (AxumStatusCode::OK, "ok")
                },
            ),
        )
        .with_state(stub_state);
    let stub_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind workflow stub server");
    let stub_addr = stub_listener.local_addr().unwrap();
    let _stub_handle = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(stub_listener, stub_app).await;
    }));
    let stub_url = format!("http://{}/hook", stub_addr);

    // 1. Create workflow with http_request node containing sensitive & non-sensitive headers.
    let wf_payload = WorkflowDefinition {
        id: "wf_hdr_redact".to_string(),
        name: "HeaderRedactionFlow".to_string(),
        description: "Test header redaction".to_string(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            WorkflowNode {
                id: "n_trig".to_string(),
                kind: "trigger_webhook".to_string(),
                label: "Webhook".to_string(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n_http".to_string(),
                kind: "http_request".to_string(),
                label: "NotifyHook".to_string(),
                x: 200.0,
                y: 0.0,
                config: json!({
                    "url": stub_url,
                    "method": "POST",
                    "headers": {
                        "Authorization": "Bearer wf-node-secret-1",
                        "X-Api-Key": "wf-api-key-secret",
                        "X-Custom-Tag": "keep-visible"
                    },
                    "body": "{\"event\":\"ping\"}"
                }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e1".to_string(),
            source: "n_trig".to_string(),
            source_port: "out".to_string(),
            target: "n_http".to_string(),
        }],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };

    let create_resp = srv
        .client
        .post(srv.url("/api/workflows"))
        .bearer_auth(api_token)
        .json(&wf_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: WorkflowDefinition = create_resp.json().await.unwrap();
    let initial_webhook_token = created.webhook_token.clone();
    assert!(
        !initial_webhook_token.is_empty(),
        "create response should include newly generated webhook_token"
    );
    let created_headers = created.nodes[1].config["headers"].as_object().unwrap();
    assert_eq!(created_headers["Authorization"], json!(""));
    assert_eq!(created_headers["X-Api-Key"], json!(""));
    assert_eq!(created_headers["X-Custom-Tag"], json!("keep-visible"));

    // 2. GET /api/workflows redacts webhook_token AND sensitive http_request headers.
    let listed: Vec<WorkflowDefinition> = srv
        .client
        .get(srv.url("/api/workflows"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let listed_wf = listed
        .iter()
        .find(|w| w.id == "wf_hdr_redact")
        .expect("workflow in list");
    assert!(listed_wf.webhook_token.is_empty());
    let listed_headers = listed_wf.nodes[1].config["headers"].as_object().unwrap();
    assert_eq!(listed_headers["Authorization"], json!(""));
    assert_eq!(listed_headers["X-Api-Key"], json!(""));
    assert_eq!(listed_headers["X-Custom-Tag"], json!("keep-visible"));

    // 3. PUT /api/workflows/:id sending back the redacted workflow preserves secrets for same origin.
    let mut same_origin_update = listed_wf.clone();
    same_origin_update.description = "Updated description".to_string();
    let put_same_resp = srv
        .client
        .put(srv.url("/api/workflows/wf_hdr_redact"))
        .bearer_auth(api_token)
        .json(&same_origin_update)
        .send()
        .await
        .unwrap();
    assert_eq!(put_same_resp.status(), StatusCode::OK);
    let updated_resp: WorkflowDefinition = put_same_resp.json().await.unwrap();
    assert!(updated_resp.webhook_token.is_empty());
    assert_eq!(
        updated_resp.nodes[1].config["headers"]["Authorization"],
        json!("")
    );
    assert_eq!(
        updated_resp.nodes[1].config["headers"]["X-Api-Key"],
        json!("")
    );

    // Verify stored SQLite workflow still has the secret headers intact.
    let stored_wf = srv
        .harness
        .db
        .get_workflow("wf_hdr_redact")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_wf.nodes[1].config["headers"]["Authorization"],
        json!("Bearer wf-node-secret-1")
    );
    assert_eq!(
        stored_wf.nodes[1].config["headers"]["X-Api-Key"],
        json!("wf-api-key-secret")
    );

    // 4. PUT /api/workflows/:id changing http_request URL origin must NOT carry over old secret headers.
    let mut cross_origin_update = updated_resp;
    cross_origin_update.nodes[1].config["url"] = json!("http://other-host.example:9999/hook");
    let put_cross_resp = srv
        .client
        .put(srv.url("/api/workflows/wf_hdr_redact"))
        .bearer_auth(api_token)
        .json(&cross_origin_update)
        .send()
        .await
        .unwrap();
    assert_eq!(put_cross_resp.status(), StatusCode::OK);
    let stored_cross = srv
        .harness
        .db
        .get_workflow("wf_hdr_redact")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_cross.nodes[1].config["headers"]["Authorization"],
        json!(""),
        "cross-origin URL change must not carry over Authorization header"
    );
    assert_eq!(
        stored_cross.nodes[1].config["headers"]["X-Api-Key"],
        json!(""),
        "cross-origin URL change must not carry over X-Api-Key header"
    );

    // Restore stub URL and secret header for execution and rotate-token tests.
    let mut restore_wf = stored_cross;
    restore_wf.nodes[1].config["url"] = json!(stub_url);
    restore_wf.nodes[1].config["headers"]["Authorization"] = json!("Bearer wf-node-secret-2");
    restore_wf.nodes[1].config["headers"]["X-Api-Key"] = json!("wf-api-key-secret-2");
    let put_restore = srv
        .client
        .put(srv.url("/api/workflows/wf_hdr_redact"))
        .bearer_auth(api_token)
        .json(&restore_wf)
        .send()
        .await
        .unwrap();
    assert_eq!(put_restore.status(), StatusCode::OK);

    // 5. POST /api/workflows/:id/rotate-token returns new webhook_token while STILL redacting node headers.
    let rotate_resp = srv
        .client
        .post(srv.url("/api/workflows/wf_hdr_redact/rotate-token"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(rotate_resp.status(), StatusCode::OK);
    let rotated: WorkflowDefinition = rotate_resp.json().await.unwrap();
    assert!(!rotated.webhook_token.is_empty());
    assert_ne!(rotated.webhook_token, initial_webhook_token);
    assert_eq!(
        rotated.nodes[1].config["headers"]["Authorization"],
        json!(""),
        "rotate-token must still redact sensitive http_request headers"
    );
    assert_eq!(
        rotated.nodes[1].config["headers"]["X-Api-Key"],
        json!(""),
        "rotate-token must still redact X-Api-Key header"
    );
    assert_eq!(
        rotated.nodes[1].config["headers"]["X-Custom-Tag"],
        json!("keep-visible")
    );

    // 6. Webhook trigger rejects missing/invalid/old tokens and executes sync & async with valid token.
    let missing_tok = srv
        .client
        .post(srv.url("/api/workflows/wf_hdr_redact/trigger"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_tok.status(), StatusCode::FORBIDDEN);

    let old_tok = srv
        .client
        .post(srv.url("/api/workflows/wf_hdr_redact/trigger"))
        .header("x-workflow-token", &initial_webhook_token)
        .send()
        .await
        .unwrap();
    assert_eq!(old_tok.status(), StatusCode::FORBIDDEN);

    // Synchronous execution delivers stored secret headers to the stub server.
    let sync_resp = srv
        .client
        .post(srv.url("/api/workflows/wf_hdr_redact/trigger"))
        .header("x-workflow-token", &rotated.webhook_token)
        .json(&json!({ "trigger": "sync" }))
        .send()
        .await
        .unwrap();
    assert_eq!(sync_resp.status(), StatusCode::OK);
    let sync_body: Value = sync_resp.json().await.unwrap();
    assert_eq!(sync_body["status"], json!("success"));

    {
        let recorded = captured_headers.lock();
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            recorded[0].get("authorization").map(String::as_str),
            Some("Bearer wf-node-secret-2")
        );
        assert_eq!(
            recorded[0].get("x-api-key").map(String::as_str),
            Some("wf-api-key-secret-2")
        );
        assert_eq!(
            recorded[0].get("x-custom-tag").map(String::as_str),
            Some("keep-visible")
        );
    }

    // Asynchronous execution (`?async=true`) queues the workflow and records a second run.
    let async_resp = srv
        .client
        .post(srv.url("/api/workflows/wf_hdr_redact/trigger?async=true"))
        .header("x-workflow-token", &rotated.webhook_token)
        .json(&json!({ "trigger": "async" }))
        .send()
        .await
        .unwrap();
    assert_eq!(async_resp.status(), StatusCode::OK);
    let async_body: Value = async_resp.json().await.unwrap();
    assert_eq!(async_body["accepted"], json!(true));
    assert_eq!(async_body["mode"], json!("async"));

    // Poll until the async run completes and appears in /api/workflows/:id/runs.
    let poll_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let runs: Vec<WorkflowRunRecord> = srv
            .client
            .get(srv.url("/api/workflows/wf_hdr_redact/runs"))
            .bearer_auth(api_token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if runs.len() >= 2
            && runs.iter().all(|r| r.status != "running")
            && captured_headers.lock().len() >= 2
        {
            assert!(runs.iter().all(|r| r.status == "success"));
            break;
        }
        assert!(
            tokio::time::Instant::now() < poll_deadline,
            "timed out waiting for async workflow webhook run to complete"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn test_gd_webhook_change_dispatch_and_emby_webhook_poster_guardrails() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-gd-emby-1";
    srv.configure_auth("admin", "GdEmbyPass123!", api_token)
        .await;

    // 1. Google Drive webhook: fail closed on blank/mismatched secret, accept change notification & custom path.
    srv.harness.seed_account("acc_gd_2").await;
    let mut drv = srv
        .harness
        .seed_drive("drv_gd_2", "acc_gd_2", "tok_0")
        .await;
    drv.watch_channel_id = "ch_gd_change_1".to_string();
    drv.watch_resource_id = "res_gd_change_1".to_string();
    srv.harness.db.upsert_drive(&drv).await.unwrap();

    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.server.gd_webhook_secret = String::new();
    cfg.server.gd_webhook_path = "/custom-gd-hook".to_string();
    cfg.server.debounce_seconds = 60;
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Blank secret fails closed on both default and custom webhook paths.
    for path in ["/gd-webhook", "/custom-gd-hook"] {
        let resp = srv
            .client
            .post(srv.url(path))
            .header("x-goog-channel-id", "ch_gd_change_1")
            .header("x-goog-channel-token", "")
            .header("x-goog-resource-state", "change")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    cfg.server.gd_webhook_secret = "gd-secret-change-1".to_string();
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Mismatched secret fails closed.
    let bad_gd = srv
        .client
        .post(srv.url("/custom-gd-hook"))
        .header("x-goog-channel-id", "ch_gd_change_1")
        .header("x-goog-channel-token", "wrong-gd-secret")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_gd.status(), StatusCode::FORBIDDEN);

    // Valid secret + channel + change notification on custom path -> 200 OK and schedules debouncer.
    let ok_gd_change = srv
        .client
        .post(srv.url("/custom-gd-hook"))
        .header("x-goog-channel-id", "ch_gd_change_1")
        .header("x-goog-channel-token", "gd-secret-change-1")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(ok_gd_change.status(), StatusCode::OK);
    assert!(
        srv.webhook_debouncer.lock().contains_key("drv_gd_2"),
        "valid GD change notification must schedule drive in webhook_debouncer"
    );

    // 2. Emby inbound webhook (`/api/webhook/emby`): fail closed auth + confined STRM delete sync.
    let strm_root = srv.media_root.join("emby_strm_root");
    std::fs::create_dir_all(&strm_root).unwrap();
    let confined_strm = strm_root.join("movie.strm");
    std::fs::write(&confined_strm, b"http://127.0.0.1/d/movie.mkv").unwrap();
    let confined_non_strm = strm_root.join("standalone.nfo");
    std::fs::write(&confined_non_strm, b"<movie/>").unwrap();

    let outside_dir = TempDir::new().unwrap();
    let outside_strm = outside_dir.path().join("outside.strm");
    std::fs::write(&outside_strm, b"http://127.0.0.1/d/outside.mkv").unwrap();

    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = String::new();
    cfg.emby_webhook.sync_delete_enabled = true;
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Blank callback_secret must fail closed (403).
    let emby_blank = srv
        .client
        .post(srv.url("/api/webhook/emby?token="))
        .json(&json!({ "Event": "library.new", "Item": { "Name": "Test", "Path": "/m" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_blank.status(), StatusCode::FORBIDDEN);

    cfg.emby_webhook.callback_secret = "emby-secret-99".to_string();
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Missing or wrong token -> 403.
    let emby_missing = srv
        .client
        .post(srv.url("/api/webhook/emby"))
        .json(&json!({ "Event": "library.new", "Item": { "Name": "Test", "Path": "/m" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_missing.status(), StatusCode::FORBIDDEN);

    let emby_wrong = srv
        .client
        .post(srv.url("/api/webhook/emby?token=bad"))
        .json(&json!({ "Event": "library.new", "Item": { "Name": "Test", "Path": "/m" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_wrong.status(), StatusCode::FORBIDDEN);

    // Valid token + library.new -> 200 OK.
    let emby_new = srv
        .client
        .post(srv.url("/api/webhook/emby?token=emby-secret-99"))
        .json(&json!({
            "Event": "library.new",
            "Item": { "Name": "Inception", "Path": "/media/Inception.strm" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_new.status(), StatusCode::OK);

    // Valid token + library.deleted targeting confined .strm -> deletes file.
    let emby_del_confined = srv
        .client
        .post(srv.url("/api/webhook/emby?token=emby-secret-99"))
        .json(&json!({
            "Event": "library.deleted",
            "Item": { "Name": "Movie", "Path": confined_strm.to_string_lossy() }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_del_confined.status(), StatusCode::OK);
    assert!(
        !confined_strm.exists(),
        "confined .strm inside configured STRM root should be deleted"
    );

    // library.deleted targeting outside .strm or non-.strm must NOT delete the file.
    let emby_del_outside = srv
        .client
        .post(srv.url("/api/webhook/emby?token=emby-secret-99"))
        .json(&json!({
            "Event": "library.deleted",
            "Item": { "Name": "Outside", "Path": outside_strm.to_string_lossy() }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_del_outside.status(), StatusCode::OK);
    assert!(
        outside_strm.exists(),
        "unconfined .strm outside STRM root must NOT be deleted"
    );

    let emby_del_nfo = srv
        .client
        .post(srv.url("/api/webhook/emby?token=emby-secret-99"))
        .json(&json!({
            "Event": "library.deleted",
            "Item": { "Name": "Nfo", "Path": confined_non_strm.to_string_lossy() }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_del_nfo.status(), StatusCode::OK);
    assert!(
        confined_non_strm.exists(),
        "non-.strm file must NOT be deleted by Emby delete sync"
    );

    // 3. Emby poster proxy (`/api/emby/poster/:server_id/:item_id`): auth, content-type, and SSRF guardrails.
    let poster_hits = Arc::new(Mutex::new(0usize));
    let hits_clone = Arc::clone(&poster_hits);
    let emby_stub_app = Router::new()
        .route(
            "/emby/Items/:item_id/Images/Primary",
            get(
                |State(hits): State<Arc<Mutex<usize>>>, AxumPath(item_id): AxumPath<String>| async move {
                    *hits.lock() += 1;
                    match item_id.as_str() {
                        "ok_png" => (
                            AxumStatusCode::OK,
                            [(header::CONTENT_TYPE, "image/png")],
                            b"\x89PNG\r\n\x1a\nposter-bytes".to_vec(),
                        )
                            .into_response(),
                        "bad_svg" => (
                            AxumStatusCode::OK,
                            [(header::CONTENT_TYPE, "image/svg+xml")],
                            b"<svg><script>alert(1)</script></svg>".to_vec(),
                        )
                            .into_response(),
                        _ => AxumStatusCode::NOT_FOUND.into_response(),
                    }
                },
            ),
        )
        .with_state(hits_clone);
    let emby_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind emby stub");
    let emby_addr = emby_listener.local_addr().unwrap();
    let _emby_stub_handle = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(emby_listener, emby_stub_app).await;
    }));

    // Save Emby server via PUT /api/config so dispatcher outbound policy stays in sync.
    let mut cfg_for_put: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    cfg_for_put.server.block_private_outbound = false;
    cfg_for_put.emby_servers = vec![EmbyServerConfig {
        id: "emby-poster-1".to_string(),
        name: "StubEmby".to_string(),
        server_type: strmflow::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", emby_addr),
        public_host: String::new(),
        api_key: "stub-emby-key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }];
    let save_emby = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&cfg_for_put)
        .send()
        .await
        .unwrap();
    assert_eq!(save_emby.status(), StatusCode::OK);

    // 3a. Unauthenticated poster proxy request -> 401 Unauthorized.
    let poster_unauth = srv
        .client
        .get(srv.url("/api/emby/poster/emby-poster-1/ok_png"))
        .send()
        .await
        .unwrap();
    assert_eq!(poster_unauth.status(), StatusCode::UNAUTHORIZED);

    // 3b. Authenticated valid PNG poster -> 200 OK with nosniff and image/png.
    let poster_ok = srv
        .client
        .get(srv.url("/api/emby/poster/emby-poster-1/ok_png"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(poster_ok.status(), StatusCode::OK);
    assert_eq!(
        poster_ok
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(
        poster_ok
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        poster_ok.bytes().await.unwrap().as_ref(),
        b"\x89PNG\r\n\x1a\nposter-bytes"
    );

    // 3c. Non-raster SVG response from Emby -> rejected as 404.
    let poster_svg = srv
        .client
        .get(srv.url("/api/emby/poster/emby-poster-1/bad_svg"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(poster_svg.status(), StatusCode::NOT_FOUND);

    // 3d. Invalid item_id characters -> rejected as 404 without hitting upstream.
    let hits_before_bad_id = *poster_hits.lock();
    let poster_bad_id = srv
        .client
        .get(srv.url("/api/emby/poster/emby-poster-1/bad!item"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(poster_bad_id.status(), StatusCode::NOT_FOUND);
    assert_eq!(*poster_hits.lock(), hits_before_bad_id);

    // 3e. Enabling block_private_outbound blocks loopback Emby poster proxy (SSRF guardrail).
    let mut cfg_ssrf: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    cfg_ssrf.server.block_private_outbound = true;
    cfg_ssrf.server.outbound_allowlist.clear();
    let save_ssrf = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .json(&cfg_ssrf)
        .send()
        .await
        .unwrap();
    assert_eq!(save_ssrf.status(), StatusCode::OK);

    let hits_before_ssrf = *poster_hits.lock();
    let poster_ssrf = srv
        .client
        .get(srv.url("/api/emby/poster/emby-poster-1/ok_png"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(poster_ssrf.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        *poster_hits.lock(),
        hits_before_ssrf,
        "SSRF guardrail must block loopback Emby poster fetch before contacting upstream"
    );
}

#[tokio::test]
async fn test_filemanager_http_boundaries_confinement_traversal_symlink_and_svg() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-fm-bounds-1";
    srv.configure_auth("admin", "FmBounds123!", api_token).await;

    let outside_dir = TempDir::new().expect("create outside dir");
    let outside_secret = outside_dir.path().join("outside_secret.txt");
    std::fs::write(&outside_secret, b"confidential-outside-data").unwrap();

    // 1. POST /api/fm/roots enforces allowed_local_roots and blocks data_dir.
    let add_outside = srv
        .client
        .post(srv.url("/api/fm/roots"))
        .bearer_auth(api_token)
        .json(&json!({
            "name": "OutsideRoot",
            "path": outside_dir.path().to_string_lossy()
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_outside.status(), StatusCode::FORBIDDEN);

    let add_data_dir = srv
        .client
        .post(srv.url("/api/fm/roots"))
        .bearer_auth(api_token)
        .json(&json!({
            "name": "DataDirRoot",
            "path": srv.harness.temp_dir.path().to_string_lossy()
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_data_dir.status(), StatusCode::FORBIDDEN);

    let confined_sub = srv.media_root.join("library");
    std::fs::create_dir_all(&confined_sub).unwrap();
    let add_confined = srv
        .client
        .post(srv.url("/api/fm/roots"))
        .bearer_auth(api_token)
        .json(&json!({
            "name": "LibraryRoot",
            "path": confined_sub.to_string_lossy()
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_confined.status(), StatusCode::OK);
    let added_root: FileManagerRoot = add_confined.json().await.unwrap();
    assert_eq!(added_root.name, "LibraryRoot");

    // 2. Confined mkdir, file write, list, and preview succeed within media_root.
    let mkdir_ok = srv
        .client
        .post(srv.url("/api/fm/mkdir"))
        .bearer_auth(api_token)
        .json(&json!({
            "medium": "local",
            "parent_path": confined_sub.to_string_lossy(),
            "name": "posters"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(mkdir_ok.status(), StatusCode::OK);

    let posters_dir = confined_sub.join("posters");
    let svg_file = posters_dir.join("banner.svg");
    std::fs::write(
        &svg_file,
        br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"><text>hi</text></svg>"#,
    )
    .unwrap();
    let html_file = posters_dir.join("note.html");
    std::fs::write(&html_file, b"<html><script>alert(1)</script></html>").unwrap();

    let list_ok = srv
        .client
        .get(srv.url("/api/fm/list"))
        .bearer_auth(api_token)
        .query(&[
            ("medium", "local"),
            ("path", posters_dir.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(list_ok.status(), StatusCode::OK);

    // 3. Path traversal (`..`) and unconfined paths are rejected across /api/fm/* endpoints.
    let traversal_target = format!("{}/../../outside_secret.txt", posters_dir.display());
    let list_outside = srv
        .client
        .get(srv.url("/api/fm/list"))
        .bearer_auth(api_token)
        .query(&[
            ("medium", "local"),
            ("path", outside_dir.path().to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(list_outside.status(), StatusCode::FORBIDDEN);

    let preview_traversal = srv
        .client
        .get(srv.url("/api/fm/preview"))
        .bearer_auth(api_token)
        .query(&[("medium", "local"), ("item_id", traversal_target.as_str())])
        .send()
        .await
        .unwrap();
    assert!(
        matches!(
            preview_traversal.status(),
            StatusCode::FORBIDDEN | StatusCode::BAD_REQUEST
        ),
        "traversal preview must be rejected, got {}",
        preview_traversal.status()
    );

    let mkdir_traversal = srv
        .client
        .post(srv.url("/api/fm/mkdir"))
        .bearer_auth(api_token)
        .json(&json!({
            "medium": "local",
            "parent_path": posters_dir.to_string_lossy(),
            "name": "../escaped_dir"
        }))
        .send()
        .await
        .unwrap();
    assert!(
        matches!(
            mkdir_traversal.status(),
            StatusCode::FORBIDDEN | StatusCode::BAD_REQUEST
        ),
        "traversal mkdir must be rejected, got {}",
        mkdir_traversal.status()
    );

    let save_outside = srv
        .client
        .put(srv.url("/api/fm/file-content"))
        .bearer_auth(api_token)
        .json(&json!({
            "medium": "local",
            "item_id": outside_secret.to_string_lossy(),
            "content": "overwritten"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(save_outside.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        std::fs::read(&outside_secret).unwrap(),
        b"confidential-outside-data"
    );

    // 4. Symlink escapes inside media_root pointing outside allowed roots are rejected (Unix).
    #[cfg(unix)]
    {
        let sym_file = posters_dir.join("escape.txt");
        std::os::unix::fs::symlink(&outside_secret, &sym_file).unwrap();
        let sym_dir = posters_dir.join("escape_dir");
        std::os::unix::fs::symlink(outside_dir.path(), &sym_dir).unwrap();

        let raw_sym = srv
            .client
            .get(srv.url("/api/fm/raw"))
            .bearer_auth(api_token)
            .query(&[
                ("medium", "local"),
                ("item_id", sym_file.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(raw_sym.status(), StatusCode::FORBIDDEN);

        let preview_sym = srv
            .client
            .get(srv.url("/api/fm/preview"))
            .bearer_auth(api_token)
            .query(&[
                ("medium", "local"),
                ("item_id", sym_file.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(preview_sym.status(), StatusCode::FORBIDDEN);

        let list_sym_dir = srv
            .client
            .get(srv.url("/api/fm/list"))
            .bearer_auth(api_token)
            .query(&[
                ("medium", "local"),
                ("path", sym_dir.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(list_sym_dir.status(), StatusCode::FORBIDDEN);
    }

    // 5. Raw `.svg` and `.html` responses carry strict sandboxing headers and attachment disposition.
    for path in [&svg_file, &html_file] {
        let resp = srv
            .client
            .get(srv.url("/api/fm/raw"))
            .bearer_auth(api_token)
            .query(&[
                ("medium", "local"),
                ("item_id", path.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        assert_eq!(
            resp.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            resp.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            resp.headers()
                .get("content-disposition")
                .and_then(|v| v.to_str().ok()),
            Some("attachment"),
            "raw {} must be served with Content-Disposition: attachment",
            path.display()
        );
    }
}

#[tokio::test]
async fn test_sse_auth_headers_config_malformed_put_and_webhook_fail_closed_boundaries() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-sse-webhook-bounds";
    srv.configure_auth("admin", "BoundsPass123!", api_token)
        .await;

    // Invalid bearer token and empty cookie must be rejected on /api/events.
    let bad_bearer = srv
        .client
        .get(srv.url("/api/events"))
        .bearer_auth("wrong-token")
        .send()
        .await
        .expect("GET /api/events with wrong bearer");
    assert_eq!(bad_bearer.status(), StatusCode::UNAUTHORIZED);

    let bad_cookie = srv
        .client
        .get(srv.url("/api/events"))
        .header(reqwest::header::COOKIE, "strmflow_session=bogus")
        .send()
        .await
        .expect("GET /api/events with bogus cookie");
    assert_eq!(bad_cookie.status(), StatusCode::UNAUTHORIZED);

    // Authorized /api/events returns text/event-stream content type.
    let ok_sse = srv
        .client
        .get(srv.url("/api/events"))
        .bearer_auth(api_token)
        .send()
        .await
        .expect("GET /api/events authorized");
    assert_eq!(ok_sse.status(), StatusCode::OK);
    let content_type = ok_sse
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("text/event-stream"),
        "expected text/event-stream, got: {}",
        content_type
    );
    drop(ok_sse);

    // Malformed JSON PUT to /api/config must be rejected without corrupting stored configuration.
    let before_cfg = srv
        .harness
        .db
        .load_config()
        .expect("load config before bad PUT");
    let bad_put = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(api_token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body("{not-valid-json")
        .send()
        .await
        .expect("PUT /api/config malformed JSON");
    assert!(
        bad_put.status() == StatusCode::BAD_REQUEST
            || bad_put.status() == StatusCode::UNPROCESSABLE_ENTITY,
        "malformed JSON must return 400 or 422, got {}",
        bad_put.status()
    );
    let after_cfg = srv
        .harness
        .db
        .load_config()
        .expect("load config after bad PUT");
    assert_eq!(before_cfg.auth.username, after_cfg.auth.username);
    assert_eq!(before_cfg.auth.api_token, after_cfg.auth.api_token);

    // Unknown workflow webhook ID must fail closed with 404.
    let missing_wf_hook = srv
        .client
        .post(srv.url("/api/webhook/workflow/nonexistent-wf-id"))
        .header("X-Webhook-Token", "any-token")
        .json(&json!({ "ping": true }))
        .send()
        .await
        .expect("POST unknown workflow webhook");
    assert_eq!(missing_wf_hook.status(), StatusCode::NOT_FOUND);
}
