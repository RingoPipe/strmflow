mod common;

use axum::{
    extract::{Path as AxumPath, Request},
    http::StatusCode as AxumStatusCode,
    response::IntoResponse,
    routing::{get, head},
    Json, Router,
};
use common::TestHarness;
use parking_lot::Mutex;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use strmflow::api::{
    build_router, ApiState, DriveDebounceState, LoginRateLimiter, ARCHIVE_DOWNLOAD_CONCURRENCY,
    BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
    WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::models::{EmbyServerConfig, MediaServerType, PathRule, SyncTask};
use tempfile::TempDir;
use tokio::net::TcpListener;

struct ApiTestServer {
    server_handle: tokio::task::JoinHandle<()>,
    client: Client,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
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

        let webhook_debouncer = Arc::new(Mutex::new(HashMap::<String, DriveDebounceState>::new()));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut server_shutdown_rx = shutdown_rx.clone();
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(Default::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![media_root.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::default())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: metrics_exporter_prometheus::PrometheusBuilder::new()
                .build_recorder()
                .handle(),
            metrics_overrides: Default::default(),
            import_root: media_root.clone(),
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
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind api test server");
        let addr: SocketAddr = listener.local_addr().expect("local addr");
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = server_shutdown_rx.changed().await;
            })
            .await;
        });

        Self {
            server_handle,
            client: Client::new(),
            shutdown_tx,
            base_url: format!("http://{}", addr),
            media_root,
            harness,
            _media_dir: media_dir,
        }
    }
}

#[tokio::test]
async fn jellyfin_webhook_alias_and_emby_endpoint_handle_item_added_and_deleted() {
    let srv = ApiTestServer::start().await;
    let strm_root = srv.media_root.join("strm");
    std::fs::create_dir_all(strm_root.join("Movies")).expect("create strm dir");

    let target_strm = strm_root.join("Movies/Inception.strm");
    let target_strm_2 = strm_root.join("Movies/Interstellar.strm");
    std::fs::write(&target_strm, "https://example.com/1").expect("write strm 1");
    std::fs::write(&target_strm_2, "https://example.com/2").expect("write strm 2");

    let mut cfg = srv.harness.coord.db.load_config().expect("load cfg");
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "jf-secret-token".to_string();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "jf-main".to_string(),
        name: "MyJellyfin".to_string(),
        server_type: MediaServerType::Jellyfin,
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "jf-key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().replace('\\', "/"),
            to_prefix: "/jellyfin_media".to_string(),
        }],
    });
    srv.harness
        .coord
        .db
        .save_config(&cfg)
        .await
        .expect("save cfg");

    // Reject invalid secret on /api/webhook/jellyfin
    let forbidden = srv
        .client
        .post(format!("{}/api/webhook/jellyfin?token=wrong", srv.base_url))
        .json(&json!({ "NotificationType": "ItemAdded", "Name": "Matrix" }))
        .send()
        .await
        .expect("send forbidden webhook");
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // ItemAdded on /api/webhook/jellyfin succeeds
    let added = srv
        .client
        .post(format!(
            "{}/api/webhook/jellyfin?token=jf-secret-token&server_id=jf-main",
            srv.base_url
        ))
        .json(&json!({
            "NotificationType": "ItemAdded",
            "Name": "Dune",
            "ItemId": "item-100",
            "ItemType": "Movie",
            "Path": "/jellyfin_media/Movies/Dune.strm",
            "ServerName": "MyJellyfin"
        }))
        .send()
        .await
        .expect("send ItemAdded");
    assert_eq!(added.status(), StatusCode::OK);

    // ItemDeleted on /api/webhook/jellyfin deletes confined STRM file
    let deleted_jf = srv
        .client
        .post(format!(
            "{}/api/webhook/jellyfin?token=jf-secret-token&server_id=jf-main",
            srv.base_url
        ))
        .json(&json!({
            "NotificationType": "ItemDeleted",
            "ItemName": "Inception",
            "Path": "/jellyfin_media/Movies/Inception.strm",
            "ServerName": "MyJellyfin"
        }))
        .send()
        .await
        .expect("send ItemDeleted to /jellyfin");
    assert_eq!(deleted_jf.status(), StatusCode::OK);
    assert!(
        !target_strm.exists(),
        "Inception.strm should be deleted via /api/webhook/jellyfin"
    );

    // ItemDeleted with Jellyfin payload on /api/webhook/emby also works
    let deleted_emby_alias = srv
        .client
        .post(format!(
            "{}/api/webhook/emby?token=jf-secret-token&server_id=jf-main",
            srv.base_url
        ))
        .json(&json!({
            "NotificationType": "ItemDeleted",
            "Name": "Interstellar",
            "Path": "/jellyfin_media/Movies/Interstellar.strm",
            "ServerName": "MyJellyfin"
        }))
        .send()
        .await
        .expect("send ItemDeleted to /emby");
    assert_eq!(deleted_emby_alias.status(), StatusCode::OK);
    assert!(
        !target_strm_2.exists(),
        "Interstellar.strm should be deleted via /api/webhook/emby with Jellyfin payload"
    );
}

#[tokio::test]
async fn audit_endpoint_reports_drift_honors_sample_limit_and_aborts_on_consecutive_429() {
    let srv = ApiTestServer::start().await;
    let strm_root = srv.media_root.join("audit_strm");
    std::fs::create_dir_all(strm_root.join("Movies")).expect("create audit strm dir");

    let head_hits = Arc::new(AtomicUsize::new(0));
    let head_hits_clone = Arc::clone(&head_hits);

    // Mock 302 target server
    let target_app = Router::new().route(
        "/file/:kind",
        head(move |AxumPath(kind): AxumPath<String>| {
            let hits = Arc::clone(&head_hits_clone);
            async move {
                hits.fetch_add(1, Ordering::AcqRel);
                match kind.as_str() {
                    "ok" => (
                        AxumStatusCode::FOUND,
                        [("location", "https://cdn.example/ok")],
                    )
                        .into_response(),
                    "broken" => AxumStatusCode::NOT_FOUND.into_response(),
                    _ if kind.starts_with("rl") => {
                        AxumStatusCode::TOO_MANY_REQUESTS.into_response()
                    }
                    _ => AxumStatusCode::OK.into_response(),
                }
            }
        }),
    );
    let target_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind target server");
    let target_addr = target_listener.local_addr().expect("target addr");
    let target_base = format!("http://{}", target_addr);
    let target_handle = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(target_listener, target_app).await;
    }));

    // Create local fixtures covering indexed/ok, unindexed/broken, and empty invalid STRM cases.
    std::fs::write(
        strm_root.join("Movies/indexed_ok.strm"),
        format!("{}/file/ok\n", target_base),
    )
    .expect("write indexed_ok");
    std::fs::write(
        strm_root.join("Movies/unindexed_broken.strm"),
        format!("{}/file/broken\n", target_base),
    )
    .expect("write unindexed_broken");
    std::fs::write(strm_root.join("Movies/invalid_empty.strm"), "   \n")
        .expect("write invalid_empty");

    // Mock Jellyfin server returning indexed_ok.strm + ghost.strm
    let jf_app = Router::new().route(
        "/Items",
        get(|req: Request| async move {
            assert_eq!(
                req.headers()
                    .get("x-emby-token")
                    .and_then(|v| v.to_str().ok()),
                Some("jf-audit-key")
            );
            Json(json!({
                "Items": [
                    {
                        "Id": "item-1",
                        "Name": "Indexed OK",
                        "Path": "/jf_root/Movies/indexed_ok.strm"
                    },
                    {
                        "Id": "item-ghost",
                        "Name": "Ghost Movie",
                        "Path": "/jf_root/Movies/ghost.strm"
                    }
                ],
                "TotalRecordCount": 2
            }))
        }),
    );
    let jf_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock jf");
    let jf_addr = jf_listener.local_addr().expect("jf addr");
    let jf_handle = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(jf_listener, jf_app).await;
    }));

    let mut cfg = srv.harness.coord.db.load_config().expect("load cfg");
    cfg.auth.enabled = false;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "jf-audit".to_string(),
        name: "AuditJF".to_string(),
        server_type: MediaServerType::Jellyfin,
        enabled: true,
        host: format!("http://{}", jf_addr),
        public_host: String::new(),
        api_key: "jf-audit-key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().replace('\\', "/"),
            to_prefix: "/jf_root".to_string(),
        }],
    });
    srv.harness
        .coord
        .db
        .save_config(&cfg)
        .await
        .expect("save cfg");

    let resp = srv
        .client
        .post(format!("{}/api/emby/jf-audit/audit", srv.base_url))
        .json(&json!({
            "check_302": true,
            "sample_limit": 50,
            "timeout_ms": 3000
        }))
        .send()
        .await
        .expect("call audit endpoint");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("parse audit json");

    assert_eq!(body["server_item_count"], 2);
    assert_eq!(body["local_strm_count"], 3);
    assert_eq!(body["ghost_server_items"].as_array().unwrap().len(), 1);
    assert_eq!(body["ghost_server_items"][0]["item_id"], "item-ghost");
    assert_eq!(body["unindexed_local_strms"].as_array().unwrap().len(), 1);
    assert!(body["unindexed_local_strms"][0]["local_path"]
        .as_str()
        .unwrap()
        .ends_with("unindexed_broken.strm"));
    assert_eq!(body["invalid_strm_files"].as_array().unwrap().len(), 1);
    assert_eq!(body["probe_summary"]["sampled_count"], 2);
    assert_eq!(body["probe_summary"]["ok_2xx_3xx"], 1);
    assert_eq!(body["probe_summary"]["broken_4xx_5xx"], 1);
    assert_eq!(body["dead_302_samples"].as_array().unwrap().len(), 1);
    assert_eq!(body["probe_summary"]["aborted_due_to_429"], false);

    // Verify sample_limit cap + consecutive 429 abort on a dedicated task root
    let rl_root = srv.media_root.join("rl_strm");
    std::fs::create_dir_all(&rl_root).expect("create rl dir");
    for idx in 0..12 {
        std::fs::write(
            rl_root.join(format!("item_{:02}.strm", idx)),
            format!("{}/file/rl{}\n", target_base, idx),
        )
        .expect("write rl strm");
    }
    let task = SyncTask {
        id: "task-rl".to_string(),
        name: "RateLimitTask".to_string(),
        strm_output_dir: rl_root.to_string_lossy().to_string(),
        ..Default::default()
    };
    srv.harness
        .coord
        .db
        .upsert_task(&task)
        .await
        .expect("save rl task");

    head_hits.store(0, Ordering::Release);
    let rl_resp = srv
        .client
        .post(format!("{}/api/emby/jf-audit/audit", srv.base_url))
        .json(&json!({
            "task_id": "task-rl",
            "check_302": true,
            "sample_limit": 10,
            "timeout_ms": 3000
        }))
        .send()
        .await
        .expect("call audit with 429 targets");
    assert_eq!(rl_resp.status(), StatusCode::OK);
    let rl_body: Value = rl_resp.json().await.expect("parse rl audit json");
    assert_eq!(rl_body["probe_summary"]["aborted_due_to_429"], true);
    assert!(
        head_hits.load(Ordering::Acquire) < 10,
        "Expected 429 abort before probing all 10 samples, got {} hits",
        head_hits.load(Ordering::Acquire)
    );

    target_handle.abort();
    jf_handle.abort();
}

#[tokio::test]
async fn test_audit_error_paths_check_302_disabled_and_webhook_path_escape_rejection() {
    let srv = ApiTestServer::start().await;
    let strm_root = srv.media_root.join("audit_edge_strm");
    std::fs::create_dir_all(strm_root.join("Movies")).expect("create strm dir");

    let head_hits = Arc::new(AtomicUsize::new(0));
    let head_hits_c = Arc::clone(&head_hits);
    let target_app = Router::new().route(
        "/file/:kind",
        head(move || {
            let hits = Arc::clone(&head_hits_c);
            async move {
                hits.fetch_add(1, Ordering::AcqRel);
                AxumStatusCode::OK.into_response()
            }
        }),
    );
    let target_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind target server");
    let target_addr = target_listener.local_addr().expect("target addr");
    let _target_handle = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(target_listener, target_app).await;
    }));

    std::fs::write(
        strm_root.join("Movies/ok.strm"),
        format!("http://{}/file/ok\n", target_addr),
    )
    .expect("write ok strm");

    let jf_app = Router::new().route(
        "/Items",
        get(|| async {
            Json(json!({
                "Items": [
                    {
                        "Id": "item-ok",
                        "Name": "OK Movie",
                        "Path": "/jf_edge/Movies/ok.strm"
                    }
                ],
                "TotalRecordCount": 1
            }))
        }),
    );
    let jf_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock jf");
    let jf_addr = jf_listener.local_addr().expect("jf addr");
    let _jf_handle = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(jf_listener, jf_app).await;
    }));

    let mut cfg = srv.harness.coord.db.load_config().expect("load cfg");
    cfg.auth.enabled = false;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "edge-secret".to_string();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "jf-edge".to_string(),
        name: "EdgeJF".to_string(),
        server_type: MediaServerType::Jellyfin,
        enabled: true,
        host: format!("http://{}", jf_addr),
        public_host: String::new(),
        api_key: "jf-edge-key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().replace('\\', "/"),
            to_prefix: "/jf_edge".to_string(),
        }],
    });
    srv.harness
        .coord
        .db
        .save_config(&cfg)
        .await
        .expect("save cfg");

    // Auditing a nonexistent server ID must return 404 Not Found.
    let missing_srv = srv
        .client
        .post(format!("{}/api/emby/does-not-exist/audit", srv.base_url))
        .json(&json!({ "check_302": false }))
        .send()
        .await
        .expect("call missing server audit");
    assert_eq!(missing_srv.status(), StatusCode::NOT_FOUND);

    // Auditing with a nonexistent task_id must return a 4xx error.
    let missing_task = srv
        .client
        .post(format!("{}/api/emby/jf-edge/audit", srv.base_url))
        .json(&json!({ "task_id": "no-such-task", "check_302": false }))
        .send()
        .await
        .expect("call missing task audit");
    assert!(
        missing_task.status().is_client_error(),
        "nonexistent task_id must return 4xx, got {}",
        missing_task.status()
    );

    // check_302=false must skip all HEAD probes while still returning accurate counts.
    let no_probe = srv
        .client
        .post(format!("{}/api/emby/jf-edge/audit", srv.base_url))
        .json(&json!({ "check_302": false, "sample_limit": 50 }))
        .send()
        .await
        .expect("call audit with check_302=false");
    assert_eq!(no_probe.status(), StatusCode::OK);
    let no_probe_body: Value = no_probe.json().await.expect("parse no_probe json");
    assert_eq!(no_probe_body["server_item_count"], 1);
    assert_eq!(no_probe_body["local_strm_count"], 1);
    assert_eq!(no_probe_body["probe_summary"]["sampled_count"], 0);
    assert_eq!(
        head_hits.load(Ordering::Acquire),
        0,
        "check_302=false must not issue any HTTP HEAD probes"
    );

    // ItemDeleted webhook attempting path traversal outside strm_root must not delete outside files.
    let outside_strm = srv.media_root.join("outside_secret.strm");
    std::fs::write(&outside_strm, "https://example.com/keep").expect("write outside strm");
    let traversal_resp = srv
        .client
        .post(format!(
            "{}/api/webhook/jellyfin?token=edge-secret&server_id=jf-edge",
            srv.base_url
        ))
        .json(&json!({
            "NotificationType": "ItemDeleted",
            "Name": "Escape",
            "Path": "/jf_edge/../outside_secret.strm",
            "ServerName": "EdgeJF"
        }))
        .send()
        .await
        .expect("send traversal webhook");
    assert!(
        traversal_resp.status().is_success() || traversal_resp.status().is_client_error(),
        "unexpected status on traversal webhook: {}",
        traversal_resp.status()
    );
    assert!(
        outside_strm.exists(),
        "path traversal via ItemDeleted webhook must never delete files outside strm_root"
    );
}
