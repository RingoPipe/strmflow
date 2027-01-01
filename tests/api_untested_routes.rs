mod common;

use common::{
    drive_folder_json, drive_video_json, wait_until, AbortOnDrop, MockResponse, TestHarness,
};
use parking_lot::Mutex;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::api::{
    build_router, ApiState, LoginRateLimiter, ARCHIVE_DOWNLOAD_CONCURRENCY,
    BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
    WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::models::{
    CloudNode, EmbyServerConfig, FileManagerRoot, RcloneTarget, SyncExecutionStats,
};
use tempfile::TempDir;

const TEST_API_TOKEN: &str = "tok-api-untested-routes-test";

struct ApiTestServer {
    base_url: String,
    media_root: PathBuf,
    log_dir: PathBuf,
    client: Client,
    anon_client: Client,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    _server_handle: AbortOnDrop,
    harness: TestHarness,
    // Keep TempDirs last so SQLite/coordinator drop before directory cleanup on Windows.
    _media_dir: TempDir,
}

impl Drop for ApiTestServer {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
    }
}

impl ApiTestServer {
    async fn start() -> Self {
        let media_dir = TempDir::new().expect("create separate media temp dir");
        let media_root = media_dir.path().join("media");
        let log_dir = media_dir.path().join("logs");
        std::fs::create_dir_all(&media_root).expect("create media root");
        std::fs::create_dir_all(&log_dir).expect("create log dir");

        let harness =
            TestHarness::new_with_allowed_local_roots(vec![media_root.clone(), log_dir.clone()])
                .await;

        let mut cfg = harness.db.load_config().expect("load default config");
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.api_token = TEST_API_TOKEN.to_string();
        cfg.logging.log_save_enabled = false;
        cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "fmroot-media".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        harness
            .db
            .save_config(&cfg)
            .await
            .expect("save test auth config");
        harness.coord.update_logging_config(cfg.logging.clone());
        harness.coord.refresh_validated_log_dir();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut server_shutdown_rx = shutdown_rx.clone();
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![media_root.clone(), log_dir.clone()],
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
                let _ = server_shutdown_rx.wait_for(|&shutdown| shutdown).await;
            })
            .await;
        });

        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", TEST_API_TOKEN))
                .expect("valid bearer header"),
        );
        let client = Client::builder()
            .default_headers(default_headers)
            .build()
            .expect("build auth reqwest client");
        let anon_client = Client::builder()
            .build()
            .expect("build anon reqwest client");

        Self {
            base_url: format!("http://{}", addr),
            media_root,
            log_dir,
            client,
            anon_client,
            shutdown_tx,
            _server_handle: AbortOnDrop(server_handle),
            harness,
            _media_dir: media_dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        self.harness.coord.shutdown_log_writer().await;
    }
}

fn make_rclone_target(id: &str, host: &str) -> RcloneTarget {
    RcloneTarget {
        id: id.into(),
        name: "MockRclone".into(),
        enabled: true,
        host: host.into(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }
}

fn make_emby_server(id: &str, host: &str, api_key: &str) -> EmbyServerConfig {
    EmbyServerConfig {
        id: id.into(),
        name: "MockEmby".into(),
        server_type: strmflow::models::MediaServerType::Emby,
        enabled: true,
        host: host.into(),
        public_host: String::new(),
        api_key: api_key.into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }
}

fn make_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }
}

#[tokio::test]
async fn test_drives_untested_http_routes() {
    let srv = ApiTestServer::start().await;
    let mut acc = srv.harness.seed_account("acc-drv").await;
    acc.read_only_lock = false;
    srv.harness.db.upsert_account(&acc).await.unwrap();
    let mut drv = srv.harness.seed_drive("drv-1", "acc-drv", "tok_100").await;
    drv.total_nodes = 3;
    srv.harness.db.upsert_drive(&drv).await.unwrap();

    // Seed duplicate sibling folders + video node
    srv.harness
        .db
        .upsert_node(&make_node("fld-a", "drv-1", "drv-1", "Movies", true, 0))
        .await
        .unwrap();
    srv.harness
        .db
        .upsert_node(&make_node("fld-b", "drv-1", "drv-1", "Movies", true, 0))
        .await
        .unwrap();
    srv.harness
        .db
        .upsert_node(&make_node(
            "vid-1", "drv-1", "fld-a", "Film.mkv", false, 1_000_000,
        ))
        .await
        .unwrap();

    // Auth enforcement across all 8 drive endpoints
    for (method, path) in [
        ("POST", "/api/drives/drv-1/pull-tree"),
        ("POST", "/api/drives/drv-1/incremental"),
        ("POST", "/api/drives/drv-1/watch"),
        ("DELETE", "/api/drives/drv-1/watch"),
        ("GET", "/api/drives/drv-1/browse"),
        ("GET", "/api/drives/drv-1/duplicates"),
        ("POST", "/api/drives/drv-1/dedupe"),
        ("POST", "/api/drives/drv-1/dedupe/start"),
    ] {
        let req = match method {
            "GET" => srv.anon_client.get(srv.url(path)),
            "DELETE" => srv.anon_client.delete(srv.url(path)),
            _ => srv.anon_client.post(srv.url(path)).json(&json!({})),
        };
        let resp = req.send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must require auth",
            method,
            path
        );
    }

    // GET /api/drives/:id/browse
    let browse_resp = srv
        .client
        .get(srv.url("/api/drives/drv-1/browse"))
        .send()
        .await
        .unwrap();
    assert_eq!(browse_resp.status(), StatusCode::OK);
    let browse_json: Value = browse_resp.json().await.unwrap();
    assert_eq!(browse_json["parent_id"], "drv-1");
    assert_eq!(browse_json["items"].as_array().unwrap().len(), 2);

    // GET /api/drives/:id/duplicates (404 on missing drive + 200 on seeded drive)
    let dup_404 = srv
        .client
        .get(srv.url("/api/drives/missing-drive/duplicates"))
        .send()
        .await
        .unwrap();
    assert_eq!(dup_404.status(), StatusCode::NOT_FOUND);
    let dup_ok = srv
        .client
        .get(srv.url("/api/drives/drv-1/duplicates"))
        .send()
        .await
        .unwrap();
    assert_eq!(dup_ok.status(), StatusCode::OK);
    let dup_json: Value = dup_ok.json().await.unwrap();
    assert!(dup_json["duplicate_dir_groups"].as_u64().unwrap() >= 1);

    // POST /api/drives/:id/dedupe (404 on missing drive + dry-run happy path)
    let dedupe_bad = srv
        .client
        .post(srv.url("/api/drives/missing-drive/dedupe"))
        .json(&json!({ "dry_run": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(dedupe_bad.status(), StatusCode::NOT_FOUND);
    let dedupe_ok = srv
        .client
        .post(srv.url("/api/drives/drv-1/dedupe"))
        .json(&json!({ "dry_run": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(dedupe_ok.status(), StatusCode::OK);
    let dedupe_json: Value = dedupe_ok.json().await.unwrap();
    assert_eq!(dedupe_json["dry_run"], true);

    // POST /api/drives/:id/dedupe/start (async start)
    let start_bad = srv
        .client
        .post(srv.url("/api/drives/missing-drive/dedupe/start"))
        .json(&json!({ "dry_run": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_bad.status(), StatusCode::NOT_FOUND);
    let start_ok = srv
        .client
        .post(srv.url("/api/drives/drv-1/dedupe/start"))
        .json(&json!({ "dry_run": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_ok.status(), StatusCode::OK);
    let start_json: Value = start_ok.json().await.unwrap();
    assert_eq!(start_json["started"], true);

    // Wait deterministically for the dry-run background dedupe job to finish before pull-tree.
    wait_until(
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(20),
        || async { srv.harness.coord.list_active_jobs().is_empty() },
        "dry-run dedupe background job completion",
    )
    .await;

    // POST /api/drives/:id/watch (rejects missing https public_url, then succeeds)
    let watch_bad = srv
        .client
        .post(srv.url("/api/drives/drv-1/watch"))
        .send()
        .await
        .unwrap();
    assert_eq!(watch_bad.status(), StatusCode::BAD_REQUEST);

    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.server.public_url = "https://strmflow.example.com".into();
    cfg.server.gd_webhook_secret = "wh-secret-1".into();
    srv.harness.db.save_config(&cfg).await.unwrap();

    let watch_ok = srv
        .client
        .post(srv.url("/api/drives/drv-1/watch"))
        .send()
        .await
        .unwrap();
    assert_eq!(watch_ok.status(), StatusCode::OK);
    let watch_json: Value = watch_ok.json().await.unwrap();
    assert!(!watch_json["watch_channel_id"].as_str().unwrap().is_empty());

    // DELETE /api/drives/:id/watch (404 on missing drive + 200 clears watch channel)
    let stop_404 = srv
        .client
        .delete(srv.url("/api/drives/missing-drive/watch"))
        .send()
        .await
        .unwrap();
    assert_eq!(stop_404.status(), StatusCode::NOT_FOUND);
    let stop_ok = srv
        .client
        .delete(srv.url("/api/drives/drv-1/watch"))
        .send()
        .await
        .unwrap();
    assert_eq!(stop_ok.status(), StatusCode::OK);
    let stop_json: Value = stop_ok.json().await.unwrap();
    assert_eq!(stop_json["watch_channel_id"], "");

    // POST /api/drives/:id/incremental
    let inc_bad = srv
        .client
        .post(srv.url("/api/drives/missing-drive/incremental"))
        .send()
        .await
        .unwrap();
    assert_eq!(inc_bad.status(), StatusCode::NOT_FOUND);
    srv.harness.mock.push_changes(MockResponse::ok(json!({
        "changes": [],
        "newStartPageToken": "tok_101"
    })));
    let inc_ok = srv
        .client
        .post(srv.url("/api/drives/drv-1/incremental?dry_run=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(inc_ok.status(), StatusCode::OK);

    // POST /api/drives/:id/pull-tree
    let pull_bad = srv
        .client
        .post(srv.url("/api/drives/missing-drive/pull-tree"))
        .send()
        .await
        .unwrap();
    assert_eq!(pull_bad.status(), StatusCode::NOT_FOUND);
    srv.harness.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld-a", "drv-1", "Movies"),
            drive_video_json("vid-1", "fld-a", "Film.mkv", 1_000_000)
        ]
    })));
    let pull_ok = srv
        .client
        .post(srv.url("/api/drives/drv-1/pull-tree"))
        .send()
        .await
        .unwrap();
    assert_eq!(pull_ok.status(), StatusCode::OK);
    let pull_json: Value = pull_ok.json().await.expect("parse pull-tree JSON");
    assert_eq!(pull_json["started"], true);

    wait_until(
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(20),
        || async { srv.harness.coord.list_active_jobs().is_empty() },
        "pull-tree background job completion",
    )
    .await;

    srv.shutdown().await;
}

#[tokio::test]
async fn test_filemanager_untested_http_routes() {
    let srv = ApiTestServer::start().await;
    let _acc = srv.harness.seed_account("acc-fm").await;
    srv.harness.seed_drive("drv-fm", "acc-fm", "tok_fm").await;
    srv.harness
        .db
        .upsert_node(&make_node("fld-fm", "drv-fm", "drv-fm", "Movies", true, 0))
        .await
        .unwrap();
    srv.harness
        .db
        .upsert_node(&make_node(
            "vid-fm", "drv-fm", "fld-fm", "Demo.mkv", false, 5_000_000,
        ))
        .await
        .unwrap();

    let strm_out_dir = srv.media_root.join("strm_gen");
    let pending_init_dir = srv.media_root.join("to_init_root");
    let local_sample = srv.media_root.join("ep01.mkv");
    std::fs::write(&local_sample, "video").unwrap();

    // Configure an uninitialized root + Rclone target + Emby server
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "fmroot-init".into(),
        name: "PendingInit".into(),
        path: pending_init_dir.to_string_lossy().to_string(),
    });
    cfg.rclone_targets
        .push(make_rclone_target("rc-fm", &srv.harness.mock.base_url));
    cfg.emby_servers.push(make_emby_server(
        "emby-fm",
        &srv.harness.mock.base_url,
        "key-fm",
    ));
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Auth enforcement across all 6 filemanager endpoints
    for (method, path) in [
        ("GET", "/api/fm/media"),
        ("POST", "/api/fm/roots/init"),
        ("DELETE", "/api/fm/roots/fmroot-init"),
        ("POST", "/api/fm/batch-rename/preview"),
        ("POST", "/api/fm/generate-strm"),
        ("POST", "/api/fm/notify-refresh"),
    ] {
        let req = match method {
            "GET" => srv.anon_client.get(srv.url(path)),
            "DELETE" => srv.anon_client.delete(srv.url(path)),
            _ => srv.anon_client.post(srv.url(path)).json(&json!({})),
        };
        let resp = req.send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must require auth",
            method,
            path
        );
    }

    // GET /api/fm/media
    let media_resp = srv
        .client
        .get(srv.url("/api/fm/media"))
        .send()
        .await
        .unwrap();
    assert_eq!(media_resp.status(), StatusCode::OK);
    let media_json: Value = media_resp.json().await.unwrap();
    assert!(media_json.as_array().unwrap().len() >= 2);

    // POST /api/fm/roots/init (rejects unconfigured/empty path, succeeds on configured root)
    let init_bad = srv
        .client
        .post(srv.url("/api/fm/roots/init"))
        .json(&json!({ "path": "" }))
        .send()
        .await
        .unwrap();
    assert_eq!(init_bad.status(), StatusCode::BAD_REQUEST);
    let init_forbidden = srv
        .client
        .post(srv.url("/api/fm/roots/init"))
        .json(&json!({ "path": srv.media_root.join("unconfigured_sub").to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(init_forbidden.status(), StatusCode::FORBIDDEN);
    let init_ok = srv
        .client
        .post(srv.url("/api/fm/roots/init"))
        .json(&json!({ "path": pending_init_dir.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(init_ok.status(), StatusCode::OK);
    assert!(pending_init_dir.is_dir());

    // DELETE /api/fm/roots/:id
    let del_root = srv
        .client
        .delete(srv.url("/api/fm/roots/fmroot-init"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_root.status(), StatusCode::OK);
    let updated_cfg = srv.harness.db.load_config().unwrap();
    assert!(!updated_cfg
        .file_manager_roots
        .iter()
        .any(|r| r.id == "fmroot-init"));

    // POST /api/fm/batch-rename/preview (rejects invalid regex, succeeds on affix rule)
    let preview_bad = srv
        .client
        .post(srv.url("/api/fm/batch-rename/preview"))
        .json(&json!({
            "medium": "local",
            "items": [{
                "id": local_sample.to_string_lossy(),
                "name": "ep01.mkv",
                "is_dir": false,
                "parent_id": srv.media_root.to_string_lossy()
            }],
            "rule": { "mode": "replace", "find": "[unclosed", "replace": "x", "use_regex": true }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(preview_bad.status(), StatusCode::BAD_REQUEST);
    let preview_ok = srv
        .client
        .post(srv.url("/api/fm/batch-rename/preview"))
        .json(&json!({
            "medium": "local",
            "items": [{
                "id": local_sample.to_string_lossy(),
                "name": "ep01.mkv",
                "is_dir": false,
                "parent_id": srv.media_root.to_string_lossy()
            }],
            "rule": { "mode": "affix", "prefix": "Show_" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(preview_ok.status(), StatusCode::OK);
    let preview_rows: Value = preview_ok.json().await.unwrap();
    assert_eq!(preview_rows[0]["new_name"], "Show_ep01.mkv");

    // POST /api/fm/generate-strm (rejects missing drive, generates STRM on happy path)
    let gen_bad = srv
        .client
        .post(srv.url("/api/fm/generate-strm"))
        .json(&json!({
            "drive_id": "missing-drv",
            "item_ids": ["vid-fm"],
            "output_dir": strm_out_dir.to_string_lossy()
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(gen_bad.status(), StatusCode::BAD_REQUEST);
    let gen_ok = srv
        .client
        .post(srv.url("/api/fm/generate-strm"))
        .json(&json!({
            "drive_id": "drv-fm",
            "item_ids": ["vid-fm"],
            "output_dir": strm_out_dir.to_string_lossy(),
            "min_video_size_mb": 0,
            "dry_run": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(gen_ok.status(), StatusCode::OK);
    let gen_json: Value = gen_ok.json().await.unwrap();
    assert_eq!(gen_json["strm_created"], 1);

    // POST /api/fm/notify-refresh
    let notify_ok = srv
        .client
        .post(srv.url("/api/fm/notify-refresh"))
        .json(&json!({
            "medium": "local",
            "paths": ["/media/movies"],
            "refresh_rclone": true,
            "refresh_emby": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(notify_ok.status(), StatusCode::OK);
    let notify_json: Value = notify_ok.json().await.unwrap();
    assert!(notify_json["succeeded"].as_u64().unwrap() >= 2);

    srv.shutdown().await;
}

#[tokio::test]
async fn test_accounts_audit_http_route() {
    let srv = ApiTestServer::start().await;
    let _acc = srv.harness.seed_account("acc-audit-1").await;

    // Auth enforcement
    let unauth = srv
        .anon_client
        .post(srv.url("/api/accounts/audit"))
        .json(&json!({ "pool_id": "" }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Missing pool_id -> 404
    let missing_pool = srv
        .client
        .post(srv.url("/api/accounts/audit"))
        .json(&json!({ "pool_id": "nonexistent-pool" }))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_pool.status(), StatusCode::NOT_FOUND);

    // Happy path auditing all accounts via mock /token
    let ok = srv
        .client
        .post(srv.url("/api/accounts/audit"))
        .json(&json!({ "pool_id": "" }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let body: Value = ok.json().await.unwrap();
    assert_eq!(body["total"], 1);
    assert_eq!(body["ok_count"], 1);
    assert_eq!(body["items"][0]["status"], "ok");

    srv.shutdown().await;
}

#[tokio::test]
async fn test_integrations_untested_http_routes() {
    let srv = ApiTestServer::start().await;

    // Auth enforcement across all 3 integration endpoints
    for path in [
        "/api/emby/force-refresh",
        "/api/actions/rclone-full-refresh",
        "/api/test/regex-preview",
    ] {
        let resp = srv
            .anon_client
            .post(srv.url(path))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "POST {} must require auth",
            path
        );
    }

    // POST /api/actions/rclone-full-refresh rejects when no Rclone targets are enabled
    let rc_empty = srv
        .client
        .post(srv.url("/api/actions/rclone-full-refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(rc_empty.status(), StatusCode::BAD_REQUEST);

    // POST /api/emby/force-refresh rejects empty target_path
    let emby_bad = srv
        .client
        .post(srv.url("/api/emby/force-refresh"))
        .json(&json!({ "target_path": "" }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_bad.status(), StatusCode::BAD_REQUEST);

    // Configure enabled Emby + Rclone targets pointing to MockDriveServer
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.emby_servers.push(make_emby_server(
        "emby-int",
        &srv.harness.mock.base_url,
        "key-int",
    ));
    cfg.rclone_targets
        .push(make_rclone_target("rc-int", &srv.harness.mock.base_url));
    srv.harness.db.save_config(&cfg).await.unwrap();

    // POST /api/emby/force-refresh happy path
    let emby_ok = srv
        .client
        .post(srv.url("/api/emby/force-refresh"))
        .json(&json!({
            "server_id": "emby-int",
            "target_path": "/media/movies/Demo",
            "replace_all_metadata": false,
            "replace_all_images": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(emby_ok.status(), StatusCode::OK);
    let emby_json: Value = emby_ok.json().await.unwrap();
    assert!(!emby_json["results"].as_array().unwrap().is_empty());

    // POST /api/actions/rclone-full-refresh happy path
    let rc_ok = srv
        .client
        .post(srv.url("/api/actions/rclone-full-refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(rc_ok.status(), StatusCode::OK);
    let rc_json: Value = rc_ok.json().await.unwrap();
    assert!(!rc_json["results"].as_array().unwrap().is_empty());
    assert!(srv.harness.mock.count_requests("/vfs/refresh") >= 1);

    // POST /api/test/regex-preview (invalid regex -> 400, valid regex -> 200)
    let regex_bad = srv
        .client
        .post(srv.url("/api/test/regex-preview"))
        .json(&json!({
            "sample_path": "/MediaDrive/Movies/A.mkv",
            "rules": [{ "regex": "[bad", "replacement": "/dst", "enabled": true }]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(regex_bad.status(), StatusCode::BAD_REQUEST);

    let regex_ok = srv
        .client
        .post(srv.url("/api/test/regex-preview"))
        .json(&json!({
            "sample_path": "/MediaDrive/Movies/A.mkv",
            "rules": [{ "regex": "^/MediaDrive", "replacement": "/mnt/gd", "enabled": true }]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(regex_ok.status(), StatusCode::OK);
    let regex_json: Value = regex_ok.json().await.unwrap();
    assert_eq!(regex_json["matched"], true);
    assert_eq!(regex_json["output_path"], "/mnt/gd/Movies/A.mkv");

    srv.shutdown().await;
}

#[tokio::test]
async fn test_system_untested_http_routes() {
    let srv = ApiTestServer::start().await;

    // Auth enforcement across all 3 system endpoints
    for (method, path) in [
        ("GET", "/api/dashboard/media"),
        ("POST", "/api/logs/clear-files"),
        ("GET", "/api/history"),
    ] {
        let req = if method == "GET" {
            srv.anon_client.get(srv.url(path))
        } else {
            srv.anon_client.post(srv.url(path))
        };
        let resp = req.send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must require auth",
            method,
            path
        );
    }

    // GET /api/dashboard/media (both without and with Emby)
    let dash_no_emby = srv
        .client
        .get(srv.url("/api/dashboard/media?include_emby=false"))
        .send()
        .await
        .unwrap();
    assert_eq!(dash_no_emby.status(), StatusCode::OK);
    let dash_json: Value = dash_no_emby.json().await.unwrap();
    assert_eq!(dash_json["emby_connected"], false);

    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.emby_servers.push(make_emby_server(
        "emby-dash",
        &srv.harness.mock.base_url,
        "key-dash",
    ));
    srv.harness.db.save_config(&cfg).await.unwrap();

    let dash_with_emby = srv
        .client
        .get(srv.url("/api/dashboard/media?include_emby=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(dash_with_emby.status(), StatusCode::OK);
    let dash_emby_json: Value = dash_with_emby.json().await.unwrap();
    assert_eq!(dash_emby_json["emby_connected"], true);

    // POST /api/logs/clear-files cleans strmflow-*.log inside configured TempDir log_dir
    let fake_log = srv.log_dir.join("strmflow-2026-01-01.log");
    std::fs::write(&fake_log, "sample log line\n").unwrap();
    let clear_resp = srv
        .client
        .post(srv.url("/api/logs/clear-files"))
        .send()
        .await
        .unwrap();
    assert_eq!(clear_resp.status(), StatusCode::OK);
    let clear_json: Value = clear_resp.json().await.unwrap();
    assert_eq!(clear_json["removed_files"], 1);
    assert!(!fake_log.exists());

    // GET /api/history returns recorded SyncExecutionStats
    let stats = SyncExecutionStats {
        task_id: "task-hist-1".into(),
        task_name: "HistoryTask".into(),
        mode: "Manual".into(),
        dry_run: false,
        duration_ms: 42,
        strm_created: 3,
        ..Default::default()
    };
    srv.harness.db.append_history(&stats).await.unwrap();
    let hist_resp = srv
        .client
        .get(srv.url("/api/history"))
        .send()
        .await
        .unwrap();
    assert_eq!(hist_resp.status(), StatusCode::OK);
    let hist_json: Value = hist_resp.json().await.unwrap();
    let arr = hist_json.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0][1]["task_id"], "task-hist-1");
    assert_eq!(arr[0][1]["strm_created"], 3);

    srv.shutdown().await;
}
