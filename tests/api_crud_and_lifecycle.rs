mod common;

use chrono::Utc;
use common::TestHarness;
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
    CloudLinkType, DriveRecord, GoogleAccount, GoogleAuthType, MetaConflictPolicy,
    MetaDownloadSource, MetaLocalOnlyPolicy, PoolScheduleStrategy, StrmMode, SyncTask,
    TaskFolderMapping, WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode,
    WorkflowRunRecord,
};
use tempfile::TempDir;

const TEST_API_TOKEN: &str = "tok-api-crud-lifecycle-test";

struct ApiTestServer {
    base_url: String,
    media_root: PathBuf,
    client: Client,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    server_handle: tokio::task::JoinHandle<()>,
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

        // Configure Bearer API authentication so requests exercise the full auth middleware.
        let mut cfg = harness.db.load_config().expect("load default config");
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.api_token = TEST_API_TOKEN.to_string();
        harness
            .db
            .save_config(&cfg)
            .await
            .expect("save test auth config");

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut server_shutdown_rx = shutdown_rx.clone();
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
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
            .expect("build reqwest client");

        Self {
            base_url: format!("http://{}", addr),
            media_root,
            client,
            shutdown_tx,
            server_handle,
            harness,
            _media_dir: media_dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}

fn sample_sync_task(drive_id: &str, strm_output_dir: &str) -> SyncTask {
    SyncTask {
        id: String::new(),
        name: "Movies Sync".to_string(),
        enabled: true,
        drive_id: drive_id.to_string(),
        cloud_monitor_path: "/Movies".to_string(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: strm_output_dir.to_string(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 60,
        full_sync_interval_hours: 24,
        num_threads: 4,
        meta_download_cap: 8,
        meta_upload_streams: 2,
        meta_upload_cap: 4,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244/d".to_string(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4".to_string(),
        min_video_size_mb: 10,
        exclude_keywords: "sample".to_string(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.srt".to_string(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".to_string(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    }
}

fn sample_workflow_node(id: &str, kind: &str, config: Value) -> WorkflowNode {
    WorkflowNode {
        id: id.to_string(),
        kind: kind.to_string(),
        label: format!("Node {}", id),
        x: 100.0,
        y: 100.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

fn sample_workflow(
    name: &str,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> WorkflowDefinition {
    let now = Utc::now();
    WorkflowDefinition {
        id: String::new(),
        name: name.to_string(),
        description: "Integration test workflow".to_string(),
        enabled: true,
        webhook_token: String::new(),
        nodes,
        edges,
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    }
}

#[tokio::test]
async fn test_accounts_crud_validation_and_redaction_lifecycle() {
    let srv = ApiTestServer::start().await;

    // 1. Initially empty account list.
    let initial: Vec<GoogleAccount> = srv
        .client
        .get(srv.url("/api/accounts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(initial.is_empty());

    // 2. Reject missing required credential fields for OAuth and Service Account.
    for invalid_payload in [
        json!({
            "name": "Missing Client ID",
            "client_id": "   ",
            "client_secret": "sec-1",
            "refresh_token": "rt-1"
        }),
        json!({
            "name": "Missing Client Secret",
            "client_id": "cid-1",
            "client_secret": "",
            "refresh_token": "rt-1"
        }),
        json!({
            "name": "Missing Refresh Token",
            "client_id": "cid-1",
            "client_secret": "sec-1",
            "refresh_token": "  "
        }),
        json!({
            "name": "SA Missing Private Key",
            "auth_type": "service_account",
            "sa_private_key": ""
        }),
    ] {
        let resp = srv
            .client
            .post(srv.url("/api/accounts"))
            .json(&invalid_payload)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for payload: {}",
            invalid_payload
        );
    }

    // 3. Create OAuth account and verify response redaction + DB persistence.
    let create_resp = srv
        .client
        .post(srv.url("/api/accounts"))
        .json(&json!({
            "name": "  Primary OAuth  ",
            "client_id": "cid-primary",
            "client_secret": "csec-secret-value",
            "refresh_token": "rtok-secret-value",
            "qps_limit": 25.0,
            "enabled": true,
            "read_only_lock": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: GoogleAccount = create_resp.json().await.unwrap();
    assert!(!created.id.is_empty());
    assert_eq!(created.name, "Primary OAuth");
    assert_eq!(created.auth_type, GoogleAuthType::OAuth);
    assert_eq!(created.qps_limit, Some(25.0));
    assert!(created.read_only_lock);
    // API response must redact credentials.
    assert!(created.client_id.is_empty());
    assert!(created.client_secret.is_empty());
    assert!(created.refresh_token.is_empty());

    // Persisted record in DB retains full credentials.
    let persisted = srv
        .harness
        .db
        .get_account(&created.id)
        .await
        .unwrap()
        .expect("account persisted in db");
    assert_eq!(persisted.client_id, "cid-primary");
    assert_eq!(persisted.client_secret, "csec-secret-value");
    assert_eq!(persisted.refresh_token, "rtok-secret-value");

    // 4. List accounts returns the created account with redacted secrets.
    let listed: Vec<GoogleAccount> = srv
        .client
        .get(srv.url("/api/accounts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);
    assert!(listed[0].client_secret.is_empty());
    assert!(listed[0].refresh_token.is_empty());

    // 5. Update existing account with blank secrets: preserves stored secrets and updates metadata.
    let update_resp = srv
        .client
        .post(srv.url("/api/accounts"))
        .json(&json!({
            "id": created.id,
            "name": "Primary OAuth Renamed",
            "client_id": "",
            "client_secret": "",
            "refresh_token": "",
            "qps_limit": 50.0,
            "enabled": false,
            "read_only_lock": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated: GoogleAccount = update_resp.json().await.unwrap();
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.name, "Primary OAuth Renamed");
    assert_eq!(updated.qps_limit, Some(50.0));
    assert!(!updated.enabled);
    assert!(!updated.read_only_lock);

    let persisted_after_update = srv
        .harness
        .db
        .get_account(&created.id)
        .await
        .unwrap()
        .expect("updated account in db");
    assert_eq!(persisted_after_update.name, "Primary OAuth Renamed");
    assert_eq!(persisted_after_update.client_id, "cid-primary");
    assert_eq!(persisted_after_update.client_secret, "csec-secret-value");
    assert_eq!(persisted_after_update.refresh_token, "rtok-secret-value");

    // 6. Health snapshot & reset-health endpoints work for existing account.
    let health_resp = srv
        .client
        .get(srv.url("/api/accounts/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let health_list: Value = health_resp.json().await.unwrap();
    assert_eq!(health_list.as_array().unwrap().len(), 1);

    let reset_resp = srv
        .client
        .post(srv.url(&format!("/api/accounts/{}/reset-health", created.id)))
        .send()
        .await
        .unwrap();
    assert_eq!(reset_resp.status(), StatusCode::OK);
    assert_eq!(reset_resp.json::<Value>().await.unwrap()["ok"], json!(true));

    // 7. Missing account IDs are rejected with 404 on account-targeted sub-routes.
    let discover_missing = srv
        .client
        .post(srv.url("/api/accounts/missing-account-id/discover-drives"))
        .send()
        .await
        .unwrap();
    assert_eq!(discover_missing.status(), StatusCode::NOT_FOUND);

    let roles_missing = srv
        .client
        .post(srv.url("/api/accounts/missing-account-id/drive-roles"))
        .json(&json!({
            "admin_account_id": created.id,
            "drive_ids": ["drv-1"],
            "role": "reader"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(roles_missing.status(), StatusCode::NOT_FOUND);

    // Invalid role payload returns 400.
    let roles_bad_role = srv
        .client
        .post(srv.url(&format!("/api/accounts/{}/drive-roles", created.id)))
        .json(&json!({
            "admin_account_id": created.id,
            "drive_ids": ["drv-1"],
            "role": "super_owner_invalid"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(roles_bad_role.status(), StatusCode::BAD_REQUEST);

    // 8. Delete account and verify removal from DB and list endpoint.
    let del_resp = srv
        .client
        .delete(srv.url(&format!("/api/accounts/{}", created.id)))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(del_resp.json::<Value>().await.unwrap()["ok"], json!(true));

    assert!(srv
        .harness
        .db
        .get_account(&created.id)
        .await
        .unwrap()
        .is_none());
    let final_list: Vec<GoogleAccount> = srv
        .client
        .get(srv.url("/api/accounts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(final_list.is_empty());
}

#[tokio::test]
async fn test_pools_crud_validation_and_unbind_lifecycle() {
    let srv = ApiTestServer::start().await;
    srv.harness.seed_account("acc-p1").await;
    srv.harness.seed_account("acc-p2").await;

    // 1. Reject blank pool name with 400.
    let bad_name = srv
        .client
        .post(srv.url("/api/pools"))
        .json(&json!({
            "name": "   ",
            "account_ids": ["acc-p1"]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_name.status(), StatusCode::BAD_REQUEST);

    // 2. Create pool: verify member deduplication, trimming, and lower-bound cooldown clamping.
    let create_resp = srv
        .client
        .post(srv.url("/api/pools"))
        .json(&json!({
            "name": "  Primary Pool  ",
            "description": "  Shared drives pool  ",
            "account_ids": [" acc-p1 ", "acc-p2", "acc-p1", "  "],
            "strategy": "round_robin",
            "max_concurrency": 8,
            "cooldown_base_secs": 1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: Value = create_resp.json().await.unwrap();
    let pool_id = created["id"].as_str().unwrap().to_string();
    assert!(pool_id.starts_with("pool-"));
    assert_eq!(created["name"], json!("Primary Pool"));
    assert_eq!(created["description"], json!("Shared drives pool"));
    assert_eq!(created["account_ids"], json!(["acc-p1", "acc-p2"]));
    assert_eq!(created["max_concurrency"], json!(8));
    assert_eq!(created["cooldown_base_secs"], json!(5));

    let db_pool = srv
        .harness
        .db
        .get_pool(&pool_id)
        .await
        .unwrap()
        .expect("pool persisted in db");
    assert_eq!(db_pool.strategy, PoolScheduleStrategy::RoundRobin);
    assert_eq!(db_pool.account_ids, vec!["acc-p1", "acc-p2"]);
    let original_created_at = db_pool.created_at;

    // 3. List pools returns pools, health, and drive_roles envelope.
    let list_body: Value = srv
        .client
        .get(srv.url("/api/pools"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_body["pools"].as_array().unwrap().len(), 1);
    assert_eq!(list_body["pools"][0]["id"], json!(pool_id));
    assert_eq!(list_body["health"].as_array().unwrap().len(), 2);
    assert!(list_body["drive_roles"].is_array());

    // 4. Update pool via PUT /api/pools/:id: verify upper-bound clamping and created_at preservation.
    let update_resp = srv
        .client
        .put(srv.url(&format!("/api/pools/{}", pool_id)))
        .json(&json!({
            "name": "Primary Pool v2",
            "description": "Updated description",
            "account_ids": ["acc-p2"],
            "strategy": "failover",
            "max_concurrency": 12,
            "cooldown_base_secs": 9999
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated: Value = update_resp.json().await.unwrap();
    assert_eq!(updated["id"], json!(pool_id));
    assert_eq!(updated["name"], json!("Primary Pool v2"));
    assert_eq!(updated["account_ids"], json!(["acc-p2"]));
    assert_eq!(updated["cooldown_base_secs"], json!(600));

    let db_pool_updated = srv
        .harness
        .db
        .get_pool(&pool_id)
        .await
        .unwrap()
        .expect("updated pool in db");
    assert_eq!(db_pool_updated.strategy, PoolScheduleStrategy::Failover);
    assert_eq!(db_pool_updated.created_at, original_created_at);

    // 5. Missing pool IDs return 404 on all pool sub-routes.
    for (method, path) in [
        (
            reqwest::Method::POST,
            "/api/pools/missing-pool/reset-health",
        ),
        (reqwest::Method::POST, "/api/pools/missing-pool/test"),
        (reqwest::Method::POST, "/api/pools/missing-pool/probe-roles"),
        (reqwest::Method::GET, "/api/pools/missing-pool/sa-emails"),
        (reqwest::Method::DELETE, "/api/pools/missing-pool"),
    ] {
        let resp = srv
            .client
            .request(method.clone(), srv.url(path))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "expected 404 for {} {}",
            method,
            path
        );
    }

    // 6. Existing pool reset-health and sa-emails succeed (and sa-emails never leaks OAuth emails).
    let reset_resp = srv
        .client
        .post(srv.url(&format!("/api/pools/{}/reset-health", pool_id)))
        .send()
        .await
        .unwrap();
    assert_eq!(reset_resp.status(), StatusCode::OK);
    let reset_json: Value = reset_resp.json().await.unwrap();
    assert_eq!(reset_json["ok"], json!(true));
    assert_eq!(reset_json["reset_count"], json!(1));

    let sa_emails_resp = srv
        .client
        .get(srv.url(&format!("/api/pools/{}/sa-emails", pool_id)))
        .send()
        .await
        .unwrap();
    assert_eq!(sa_emails_resp.status(), StatusCode::OK);
    let sa_emails_json: Value = sa_emails_resp.json().await.unwrap();
    assert_eq!(sa_emails_json["count"], json!(0));
    assert_eq!(sa_emails_json["emails"], json!([]));

    // 7. Bind a drive to this pool, delete the pool, and verify drive unbinding + pool removal.
    let mut drv = srv
        .harness
        .seed_drive("drv-bound-pool", "acc-p1", "tok-1")
        .await;
    drv.pool_id = pool_id.clone();
    srv.harness.db.upsert_drive(&drv).await.unwrap();

    let del_resp = srv
        .client
        .delete(srv.url(&format!("/api/pools/{}", pool_id)))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    let del_json: Value = del_resp.json().await.unwrap();
    assert_eq!(del_json["ok"], json!(true));
    assert_eq!(del_json["unbound_drives"], json!(["MediaDrive"]));

    assert!(srv.harness.db.get_pool(&pool_id).await.unwrap().is_none());
    let unbound_drive = srv
        .harness
        .db
        .get_drive("drv-bound-pool")
        .await
        .unwrap()
        .expect("drive still exists after pool deletion");
    assert!(unbound_drive.pool_id.is_empty());
}

#[tokio::test]
async fn test_drives_crud_validation_and_persistence_lifecycle() {
    let srv = ApiTestServer::start().await;
    srv.harness.seed_account("acc-d1").await;
    srv.harness.seed_account("acc-d2").await;
    srv.harness.seed_account("acc-watch").await;

    // Create a pool to test binding on drive update.
    let pool_resp: Value = srv
        .client
        .post(srv.url("/api/pools"))
        .json(&json!({
            "name": "Drive Pool",
            "account_ids": ["acc-d1", "acc-d2"]
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pool_id = pool_resp["id"].as_str().unwrap().to_string();

    // 1. Missing required JSON fields on POST /api/drives are rejected with 422.
    for incomplete in [
        json!({ "account_id": "acc-d1", "drive_name": "Missing ID" }),
        json!({ "drive_id": "drv-1", "drive_name": "Missing Account" }),
        json!({ "drive_id": "drv-1", "account_id": "acc-d1" }),
    ] {
        let resp = srv
            .client
            .post(srv.url("/api/drives"))
            .json(&incomplete)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "expected 422 for incomplete drive payload: {}",
            incomplete
        );
    }

    // 2. Create drive via POST /api/drives and verify DB persistence & GET /api/drives.
    let create_resp = srv
        .client
        .post(srv.url("/api/drives"))
        .json(&json!({
            "drive_id": "  drv-media-01  ",
            "account_id": " acc-d1 ",
            "drive_name": "  4K Movies  ",
            "remark": "  initial remark  ",
            "is_team_drive": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: DriveRecord = create_resp.json().await.unwrap();
    assert_eq!(created.drive_id, "drv-media-01");
    assert_eq!(created.account_id, "acc-d1");
    assert_eq!(created.drive_name, "4K Movies");
    assert_eq!(created.remark, "initial remark");
    assert_eq!(created.pull_concurrency_mode, "auto");

    let persisted = srv
        .harness
        .db
        .get_drive("drv-media-01")
        .await
        .unwrap()
        .expect("drive persisted in db");
    assert_eq!(persisted.drive_name, "4K Movies");

    // 3. Re-upserting an existing drive_id preserves sync cursor state without duplicating rows.
    let mut with_cursor = persisted;
    with_cursor.start_page_token = "tok-preserved-99".to_string();
    with_cursor.total_nodes = 42;
    srv.harness.db.upsert_drive(&with_cursor).await.unwrap();

    let reupsert_resp = srv
        .client
        .post(srv.url("/api/drives"))
        .json(&json!({
            "drive_id": "drv-media-01",
            "account_id": "acc-d1",
            "drive_name": "4K Movies Updated",
            "remark": "re-upserted",
            "is_team_drive": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reupsert_resp.status(), StatusCode::OK);
    let reupserted: DriveRecord = reupsert_resp.json().await.unwrap();
    assert_eq!(reupserted.drive_name, "4K Movies Updated");
    assert_eq!(reupserted.start_page_token, "tok-preserved-99");
    assert_eq!(reupserted.total_nodes, 42);

    let drives_list: Vec<DriveRecord> = srv
        .client
        .get(srv.url("/api/drives"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(drives_list.len(), 1);

    // 4. PUT /api/drives/:id validation: missing drive (404) and invalid references (400).
    let missing_put = srv
        .client
        .put(srv.url("/api/drives/does-not-exist"))
        .json(&json!({ "remark": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_put.status(), StatusCode::NOT_FOUND);

    for invalid_ref in [
        json!({ "account_id": "nonexistent-acc", "remark": "bad acc" }),
        json!({ "watch_account_id": "nonexistent-watch", "remark": "bad watch" }),
        json!({ "pool_id": "nonexistent-pool", "remark": "bad pool" }),
    ] {
        let resp = srv
            .client
            .put(srv.url("/api/drives/drv-media-01"))
            .json(&invalid_ref)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for invalid drive reference: {}",
            invalid_ref
        );
    }

    // 5. Valid PUT /api/drives/:id updates bindings, concurrency clamps, name, and remark.
    let update_resp = srv
        .client
        .put(srv.url("/api/drives/drv-media-01"))
        .json(&json!({
            "account_id": "acc-d2",
            "watch_account_id": "acc-watch",
            "pool_id": pool_id,
            "pull_concurrency_mode": "manual",
            "pull_concurrency": 0,
            "pull_stream_cap": 999,
            "drive_name": "4K Cinema",
            "remark": "production drive"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let update_json: Value = update_resp.json().await.unwrap();
    assert_eq!(update_json["drive"]["account_id"], json!("acc-d2"));
    assert_eq!(update_json["drive"]["watch_account_id"], json!("acc-watch"));
    assert_eq!(update_json["drive"]["pool_id"], json!(pool_id));
    assert_eq!(
        update_json["drive"]["pull_concurrency_mode"],
        json!("manual")
    );
    assert_eq!(update_json["drive"]["pull_concurrency"], json!(1));
    assert_eq!(update_json["drive"]["pull_stream_cap"], json!(512));
    assert_eq!(update_json["drive"]["drive_name"], json!("4K Cinema"));
    assert_eq!(update_json["drive"]["remark"], json!("production drive"));

    let persisted_updated = srv
        .harness
        .db
        .get_drive("drv-media-01")
        .await
        .unwrap()
        .expect("updated drive in db");
    assert_eq!(persisted_updated.account_id, "acc-d2");
    assert_eq!(persisted_updated.watch_account_id, "acc-watch");
    assert_eq!(persisted_updated.pool_id, pool_id);
    assert_eq!(persisted_updated.pull_concurrency, 1);
    assert_eq!(persisted_updated.pull_stream_cap, 512);

    // 6. Recalibrate endpoint: 404 on missing drive, 200 resets calibration on existing drive.
    let recal_missing = srv
        .client
        .post(srv.url("/api/drives/missing-drive/recalibrate"))
        .send()
        .await
        .unwrap();
    assert_eq!(recal_missing.status(), StatusCode::NOT_FOUND);

    let recal_ok = srv
        .client
        .post(srv.url("/api/drives/drv-media-01/recalibrate"))
        .send()
        .await
        .unwrap();
    assert_eq!(recal_ok.status(), StatusCode::OK);
    let recal_drive: DriveRecord = recal_ok.json().await.unwrap();
    assert_eq!(recal_drive.pull_concurrency_mode, "auto");
    assert_eq!(recal_drive.pull_concurrency, 0);

    // 7. Delete drive and verify removal from DB and GET /api/drives.
    let del_resp = srv
        .client
        .delete(srv.url("/api/drives/drv-media-01"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(del_resp.json::<Value>().await.unwrap()["ok"], json!(true));
    assert!(srv
        .harness
        .db
        .get_drive("drv-media-01")
        .await
        .unwrap()
        .is_none());

    let remaining: Vec<DriveRecord> = srv
        .client
        .get(srv.url("/api/drives"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(remaining.is_empty());
}

#[tokio::test]
async fn test_tasks_crud_validation_and_persistence_lifecycle() {
    let srv = ApiTestServer::start().await;
    srv.harness.seed_account("acc-t1").await;
    srv.harness.seed_drive("drv-t1", "acc-t1", "tok-t1").await;

    let valid_strm_dir = srv.media_root.join("strm_movies");
    std::fs::create_dir_all(&valid_strm_dir).expect("create valid strm dir");
    let valid_strm_str = valid_strm_dir.to_string_lossy().to_string();

    // 1. Validation rejections on POST /api/tasks (400 Bad Request).
    let mut bad_ratio = sample_sync_task("drv-t1", &valid_strm_str);
    bad_ratio.max_delete_ratio = 1.5;

    let mut bad_threads = sample_sync_task("drv-t1", &valid_strm_str);
    bad_threads.num_threads = 513;

    let mut bad_strm_traversal = sample_sync_task("drv-t1", &valid_strm_str);
    bad_strm_traversal.strm_output_dir = format!("{}/../escape", valid_strm_str);

    let mut bad_cloud_traversal = sample_sync_task("drv-t1", &valid_strm_str);
    bad_cloud_traversal.cloud_monitor_path = "/Movies/../Secrets".to_string();

    let mut bad_base_url = sample_sync_task("drv-t1", &valid_strm_str);
    bad_base_url.cloud_base_url = "http://127.0.0.1:5244/d\nInjected".to_string();

    for (label, invalid_task) in [
        ("max_delete_ratio > 1.0", bad_ratio),
        ("num_threads > 512", bad_threads),
        ("strm_output_dir traversal", bad_strm_traversal),
        ("cloud_monitor_path traversal", bad_cloud_traversal),
        ("cloud_base_url control character", bad_base_url),
    ] {
        let resp = srv
            .client
            .post(srv.url("/api/tasks"))
            .json(&invalid_task)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for case '{}'",
            label
        );
    }

    // 2. Local path outside allowed_local_roots is rejected with 403 Forbidden.
    let outside_dir = TempDir::new().expect("create outside temp dir");
    let outside_task = sample_sync_task("drv-t1", &outside_dir.path().to_string_lossy());
    let outside_resp = srv
        .client
        .post(srv.url("/api/tasks"))
        .json(&outside_task)
        .send()
        .await
        .unwrap();
    assert_eq!(outside_resp.status(), StatusCode::FORBIDDEN);

    // 3. Create valid sync task: auto-generates UUID and persists full configuration in DB.
    let create_payload = sample_sync_task("drv-t1", &valid_strm_str);
    let create_resp = srv
        .client
        .post(srv.url("/api/tasks"))
        .json(&create_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: SyncTask = create_resp.json().await.unwrap();
    assert!(!created.id.is_empty());
    assert_eq!(created.name, "Movies Sync");
    assert_eq!(created.drive_id, "drv-t1");
    assert_eq!(created.strm_output_dir, valid_strm_str);

    let persisted = srv
        .harness
        .db
        .get_task(&created.id)
        .await
        .unwrap()
        .expect("task persisted in db");
    assert_eq!(persisted.cloud_monitor_path, "/Movies");
    assert_eq!(persisted.poll_interval_seconds, 60);
    assert_eq!(persisted.max_delete_count, 50);

    let listed: Vec<SyncTask> = srv
        .client
        .get(srv.url("/api/tasks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    // 4. Reject invalid PUT /api/tasks/:id without overwriting existing persisted config.
    let mut bad_update = created.clone();
    bad_update.folder_mappings.push(TaskFolderMapping {
        cloud_path: "/Movies/Sub".to_string(),
        cloud_folder_id: String::new(),
        strm_sub_dir: "../escape".to_string(),
        local_mount_path: String::new(),
    });
    let bad_update_resp = srv
        .client
        .put(srv.url(&format!("/api/tasks/{}", created.id)))
        .json(&bad_update)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_update_resp.status(), StatusCode::BAD_REQUEST);

    // 5. Valid PUT /api/tasks/:id updates persisted configuration.
    let mut valid_update = created.clone();
    valid_update.name = "Movies & Shows Sync".to_string();
    valid_update.enabled = false;
    valid_update.cloud_monitor_path = "/Library".to_string();
    valid_update.poll_interval_seconds = 300;
    valid_update.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "/Library/Anime".to_string(),
        cloud_folder_id: String::new(),
        strm_sub_dir: "Anime".to_string(),
        local_mount_path: String::new(),
    }];

    let update_resp = srv
        .client
        .put(srv.url(&format!("/api/tasks/{}", created.id)))
        .json(&valid_update)
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated: SyncTask = update_resp.json().await.unwrap();
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.name, "Movies & Shows Sync");
    assert!(!updated.enabled);
    assert_eq!(updated.folder_mappings.len(), 1);

    let persisted_updated = srv
        .harness
        .db
        .get_task(&created.id)
        .await
        .unwrap()
        .expect("updated task in db");
    assert_eq!(persisted_updated.name, "Movies & Shows Sync");
    assert_eq!(persisted_updated.cloud_monitor_path, "/Library");
    assert_eq!(persisted_updated.poll_interval_seconds, 300);
    assert_eq!(persisted_updated.folder_mappings.len(), 1);
    assert_eq!(persisted_updated.folder_mappings[0].strm_sub_dir, "Anime");

    // 6. Invalid task ID & missing drive reference handling on POST /api/tasks/:id/run.
    let run_missing_task = srv
        .client
        .post(srv.url("/api/tasks/nonexistent-task/run"))
        .json(&json!({
            "mode": "incremental_api",
            "dry_run": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(run_missing_task.status(), StatusCode::NOT_FOUND);

    // Create a task pointing to a nonexistent drive_id and verify run rejects it cleanly.
    let orphan_task: SyncTask = srv
        .client
        .post(srv.url("/api/tasks"))
        .json(&sample_sync_task("drv-missing-999", &valid_strm_str))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let run_missing_drive = srv
        .client
        .post(srv.url(&format!("/api/tasks/{}/run", orphan_task.id)))
        .json(&json!({
            "mode": "incremental_api",
            "dry_run": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(run_missing_drive.status(), StatusCode::BAD_REQUEST);

    // 7. Delete tasks and verify removal from DB and GET /api/tasks.
    for tid in [&created.id, &orphan_task.id] {
        let del_resp = srv
            .client
            .delete(srv.url(&format!("/api/tasks/{}", tid)))
            .send()
            .await
            .unwrap();
        assert_eq!(del_resp.status(), StatusCode::OK);
        assert!(srv.harness.db.get_task(tid).await.unwrap().is_none());
    }

    let final_tasks: Vec<SyncTask> = srv
        .client
        .get(srv.url("/api/tasks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(final_tasks.is_empty());
}

#[tokio::test]
async fn test_workflows_crud_validation_and_runs_lifecycle() {
    let srv = ApiTestServer::start().await;

    // 1. DAG & Cron validation rejections on POST /api/workflows (all return 400).
    let empty_node_id = sample_workflow(
        "Empty Node ID",
        vec![sample_workflow_node("  ", "delay", json!({ "seconds": 0 }))],
        vec![],
    );
    let duplicate_node_id = sample_workflow(
        "Duplicate Node ID",
        vec![
            sample_workflow_node("n1", "delay", json!({ "seconds": 0 })),
            sample_workflow_node("n1", "delay", json!({ "seconds": 0 })),
        ],
        vec![],
    );
    let self_loop = sample_workflow(
        "Self Loop",
        vec![sample_workflow_node("n1", "delay", json!({ "seconds": 0 }))],
        vec![WorkflowEdge {
            id: "e-self".to_string(),
            source: "n1".to_string(),
            source_port: "out".to_string(),
            target: "n1".to_string(),
        }],
    );
    let dangling_edge = sample_workflow(
        "Dangling Edge",
        vec![sample_workflow_node("n1", "delay", json!({ "seconds": 0 }))],
        vec![WorkflowEdge {
            id: "e-dangling".to_string(),
            source: "n1".to_string(),
            source_port: "out".to_string(),
            target: "ghost-node".to_string(),
        }],
    );
    let cyclic_dag = sample_workflow(
        "Cyclic DAG",
        vec![
            sample_workflow_node("a", "delay", json!({ "seconds": 0 })),
            sample_workflow_node("b", "delay", json!({ "seconds": 0 })),
        ],
        vec![
            WorkflowEdge {
                id: "e1".to_string(),
                source: "a".to_string(),
                source_port: "out".to_string(),
                target: "b".to_string(),
            },
            WorkflowEdge {
                id: "e2".to_string(),
                source: "b".to_string(),
                source_port: "out".to_string(),
                target: "a".to_string(),
            },
        ],
    );
    let invalid_cron_fields = sample_workflow(
        "Invalid Cron Fields",
        vec![sample_workflow_node(
            "cron1",
            "trigger_cron",
            json!({ "cron": "* * *" }),
        )],
        vec![],
    );
    let invalid_cron_range = sample_workflow(
        "Invalid Cron Range",
        vec![sample_workflow_node(
            "cron2",
            "trigger_cron",
            json!({ "cron": "99 3 * * *" }),
        )],
        vec![],
    );
    let invalid_cron_step = sample_workflow(
        "Invalid Cron Step",
        vec![sample_workflow_node(
            "cron3",
            "trigger_cron",
            json!({ "cron": "*/0 * * * *" }),
        )],
        vec![],
    );

    for (label, bad_wf) in [
        ("empty node id", empty_node_id),
        ("duplicate node id", duplicate_node_id),
        ("self loop", self_loop),
        ("dangling edge", dangling_edge),
        ("cyclic dag", cyclic_dag),
        ("3-field cron", invalid_cron_fields),
        ("out-of-range cron", invalid_cron_range),
        ("zero-step cron", invalid_cron_step),
    ] {
        let resp = srv
            .client
            .post(srv.url("/api/workflows"))
            .json(&bad_wf)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for invalid workflow '{}'",
            label
        );
    }

    // 2. Create valid workflow with trigger_manual + trigger_cron (valid 5-field) + delay(0).
    let valid_wf = sample_workflow(
        "Nightly Pipeline",
        vec![
            sample_workflow_node("t_manual", "trigger_manual", json!({})),
            sample_workflow_node("t_cron", "trigger_cron", json!({ "cron": "0 3 * * *" })),
            sample_workflow_node("step_delay", "delay", json!({ "seconds": 0 })),
        ],
        vec![
            WorkflowEdge {
                id: "e-manual".to_string(),
                source: "t_manual".to_string(),
                source_port: "out".to_string(),
                target: "step_delay".to_string(),
            },
            WorkflowEdge {
                id: "e-cron".to_string(),
                source: "t_cron".to_string(),
                source_port: "out".to_string(),
                target: "step_delay".to_string(),
            },
        ],
    );

    let create_resp = srv
        .client
        .post(srv.url("/api/workflows"))
        .json(&valid_wf)
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created: WorkflowDefinition = create_resp.json().await.unwrap();
    assert!(created.id.starts_with("wf-"));
    assert_eq!(created.name, "Nightly Pipeline");
    assert!(!created.webhook_token.is_empty());
    let initial_token = created.webhook_token.clone();

    // Verify DB persistence and GET /api/workflows listing.
    let db_wf = srv
        .harness
        .db
        .get_workflow(&created.id)
        .await
        .unwrap()
        .expect("workflow persisted in db");
    assert_eq!(db_wf.webhook_token, initial_token);

    let listed: Vec<WorkflowDefinition> = srv
        .client
        .get(srv.url("/api/workflows"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    // 3. Reject cyclic PUT update; accept valid PUT update while preserving blank webhook_token.
    let mut cyclic_update = created.clone();
    cyclic_update.edges.push(WorkflowEdge {
        id: "e-cycle".to_string(),
        source: "step_delay".to_string(),
        source_port: "out".to_string(),
        target: "t_manual".to_string(),
    });
    let cyclic_put = srv
        .client
        .put(srv.url(&format!("/api/workflows/{}", created.id)))
        .json(&cyclic_update)
        .send()
        .await
        .unwrap();
    assert_eq!(cyclic_put.status(), StatusCode::BAD_REQUEST);

    let mut valid_update = created.clone();
    valid_update.name = "Nightly Pipeline v2".to_string();
    valid_update.description = "Updated workflow description".to_string();
    valid_update.webhook_token.clear();

    let update_resp = srv
        .client
        .put(srv.url(&format!("/api/workflows/{}", created.id)))
        .json(&valid_update)
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated: WorkflowDefinition = update_resp.json().await.unwrap();
    assert_eq!(updated.name, "Nightly Pipeline v2");

    let db_wf_after_update = srv
        .harness
        .db
        .get_workflow(&created.id)
        .await
        .unwrap()
        .expect("updated workflow in db");
    assert_eq!(db_wf_after_update.name, "Nightly Pipeline v2");
    assert_eq!(db_wf_after_update.webhook_token, initial_token);

    // 4. Rotate webhook token: 404 on missing ID, 200 generates a new token on existing ID.
    let rotate_missing = srv
        .client
        .post(srv.url("/api/workflows/missing-wf/rotate-token"))
        .send()
        .await
        .unwrap();
    assert_eq!(rotate_missing.status(), StatusCode::NOT_FOUND);

    let rotate_resp = srv
        .client
        .post(srv.url(&format!("/api/workflows/{}/rotate-token", created.id)))
        .send()
        .await
        .unwrap();
    assert_eq!(rotate_resp.status(), StatusCode::OK);
    let rotated: WorkflowDefinition = rotate_resp.json().await.unwrap();
    assert!(!rotated.webhook_token.is_empty());
    assert_ne!(rotated.webhook_token, initial_token);

    // 5. Workflow runs lifecycle: empty initially, 404 on missing workflow run, 200 on manual run.
    let runs_before: Vec<WorkflowRunRecord> = srv
        .client
        .get(srv.url(&format!("/api/workflows/{}/runs", created.id)))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(runs_before.is_empty());

    let run_missing = srv
        .client
        .post(srv.url("/api/workflows/missing-wf/run"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(run_missing.status(), StatusCode::NOT_FOUND);

    let run_resp = srv
        .client
        .post(srv.url(&format!("/api/workflows/{}/run", created.id)))
        .json(&json!({ "payload": { "source": "integration-test" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);
    let run_rec: WorkflowRunRecord = run_resp.json().await.unwrap();
    assert_eq!(run_rec.workflow_id, created.id);
    assert_eq!(run_rec.trigger_source, "ManualRun");
    assert_eq!(run_rec.status, "success");

    let runs_after: Vec<WorkflowRunRecord> = srv
        .client
        .get(srv.url(&format!("/api/workflows/{}/runs", created.id)))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(runs_after.len(), 1);
    assert_eq!(runs_after[0].id, run_rec.id);
    assert_eq!(runs_after[0].status, "success");

    // 6. Delete workflow and verify removal from DB and GET /api/workflows.
    let del_resp = srv
        .client
        .delete(srv.url(&format!("/api/workflows/{}", created.id)))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(del_resp.json::<Value>().await.unwrap()["ok"], json!(true));
    assert!(srv
        .harness
        .db
        .get_workflow(&created.id)
        .await
        .unwrap()
        .is_none());

    let final_workflows: Vec<WorkflowDefinition> = srv
        .client
        .get(srv.url("/api/workflows"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(final_workflows.is_empty());
}

#[tokio::test]
async fn test_api_crud_malformed_payloads_and_not_found_boundaries() {
    let srv = ApiTestServer::start().await;

    // Malformed JSON payloads must return 4xx client errors (never 5xx) across CRUD routes.
    for path in [
        "/api/accounts",
        "/api/pools",
        "/api/drives",
        "/api/tasks",
        "/api/workflows",
    ] {
        let resp = srv
            .client
            .post(srv.url(path))
            .header("content-type", "application/json")
            .body("{not-valid-json")
            .send()
            .await
            .unwrap();
        assert!(
            resp.status().is_client_error(),
            "malformed JSON POST {} must return 4xx, got {}",
            path,
            resp.status()
        );
    }

    // Wrong Content-Type must be rejected with 415 Unsupported Media Type.
    let wrong_ct = srv
        .client
        .post(srv.url("/api/pools"))
        .header("content-type", "text/plain")
        .body("name=plain")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_ct.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Unsupported HTTP method on /api/accounts/:id returns 405, and missing account/pool actions return 404.
    let put_unsupported_acc = srv
        .client
        .put(srv.url("/api/accounts/nonexistent-acc"))
        .json(&json!({ "name": "Ghost Account" }))
        .send()
        .await
        .unwrap();
    assert_eq!(put_unsupported_acc.status(), StatusCode::METHOD_NOT_ALLOWED);

    let discover_missing_acc = srv
        .client
        .post(srv.url("/api/accounts/nonexistent-acc/discover-drives"))
        .send()
        .await
        .unwrap();
    assert_eq!(discover_missing_acc.status(), StatusCode::NOT_FOUND);

    // PUT /api/pools/:id performs an upsert keyed by path ID, while missing pool actions return 404.
    let upsert_pool = srv
        .client
        .put(srv.url("/api/pools/custom-upsert-pool"))
        .json(&json!({ "name": "Upserted Pool" }))
        .send()
        .await
        .unwrap();
    assert_eq!(upsert_pool.status(), StatusCode::OK);
    let upserted_body: Value = upsert_pool.json().await.unwrap();
    assert_eq!(upserted_body["id"], json!("custom-upsert-pool"));

    let missing_pool_sa = srv
        .client
        .get(srv.url("/api/pools/nonexistent-pool/sa-emails"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_pool_sa.status(), StatusCode::NOT_FOUND);

    // Switching provider_type on an existing drive or omitting OpenList host must return 400.
    srv.harness.seed_account("acc-drv-imm").await;
    srv.harness
        .seed_drive("drv-immutable-provider", "acc-drv-imm", "tok-1")
        .await;
    let switch_provider = srv
        .client
        .post(srv.url("/api/drives"))
        .json(&json!({
            "drive_id": "drv-immutable-provider",
            "account_id": "acc-drv-imm",
            "drive_name": "AttemptSwitch",
            "is_team_drive": false,
            "provider_type": "open_list",
            "provider_config": { "host": "http://127.0.0.1:5244" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(switch_provider.status(), StatusCode::BAD_REQUEST);
    assert!(
        !srv.harness
            .db
            .get_drive("drv-immutable-provider")
            .await
            .unwrap()
            .expect("existing drive preserved")
            .is_openlist(),
        "rejected provider_type change must not mutate persisted drive"
    );

    let missing_openlist_host = srv
        .client
        .post(srv.url("/api/drives"))
        .json(&json!({
            "drive_id": "ol-empty-host",
            "account_id": "",
            "drive_name": "MissingHost",
            "is_team_drive": false,
            "provider_type": "open_list",
            "provider_config": { "host": "" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_openlist_host.status(), StatusCode::BAD_REQUEST);

    // Creating a task with negative max_delete_ratio must be rejected with 400 Bad Request.
    let valid_strm_dir = srv.media_root.join("boundary_strm");
    std::fs::create_dir_all(&valid_strm_dir).unwrap();
    let mut neg_ratio_task = sample_sync_task("drv-none", &valid_strm_dir.to_string_lossy());
    neg_ratio_task.max_delete_ratio = -0.1;
    let neg_ratio_resp = srv
        .client
        .post(srv.url("/api/tasks"))
        .json(&neg_ratio_task)
        .send()
        .await
        .expect("POST /api/tasks with negative max_delete_ratio");
    assert_eq!(neg_ratio_resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_api_crud_validation_boundary_rejections_preserve_state() {
    let srv = ApiTestServer::start().await;

    // Whitespace-only pool name and unknown pool deletion must fail cleanly without creating rows.
    let blank_pool = srv
        .client
        .post(srv.url("/api/pools"))
        .json(&json!({ "name": "   " }))
        .send()
        .await
        .expect("POST /api/pools with blank name");
    assert_eq!(blank_pool.status(), StatusCode::BAD_REQUEST);
    assert!(
        srv.harness
            .db
            .list_pools()
            .await
            .expect("list pools")
            .is_empty(),
        "rejected blank pool must not persist"
    );

    // Task creation with max_delete_ratio > 1.0 or NaN-like out-of-range values must fail with 400.
    let valid_strm_dir = srv.media_root.join("boundary_strm_ratio");
    std::fs::create_dir_all(&valid_strm_dir).expect("create boundary strm dir");
    let mut high_ratio_task = sample_sync_task("drv-none", &valid_strm_dir.to_string_lossy());
    high_ratio_task.max_delete_ratio = 1.5;
    let high_ratio_resp = srv
        .client
        .post(srv.url("/api/tasks"))
        .json(&high_ratio_task)
        .send()
        .await
        .expect("POST /api/tasks with max_delete_ratio > 1.0");
    assert_eq!(high_ratio_resp.status(), StatusCode::BAD_REQUEST);
    assert!(
        srv.harness
            .db
            .list_tasks()
            .await
            .expect("list tasks")
            .is_empty(),
        "rejected task must not persist"
    );

    // Workflow creation with a cyclic DAG must be rejected with 400 and leave workflows table empty.
    let cyclic_wf = WorkflowDefinition {
        id: "wf_api_cycle".to_string(),
        name: "Cyclic".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            WorkflowNode {
                id: "n1".to_string(),
                kind: "delay".to_string(),
                label: "N1".to_string(),
                x: 0.0,
                y: 0.0,
                config: json!({ "seconds": 0 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n2".to_string(),
                kind: "delay".to_string(),
                label: "N2".to_string(),
                x: 100.0,
                y: 0.0,
                config: json!({ "seconds": 0 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e1".to_string(),
                source: "n1".to_string(),
                source_port: "out".to_string(),
                target: "n2".to_string(),
            },
            WorkflowEdge {
                id: "e2".to_string(),
                source: "n2".to_string(),
                source_port: "out".to_string(),
                target: "n1".to_string(),
            },
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    let cycle_resp = srv
        .client
        .post(srv.url("/api/workflows"))
        .json(&cyclic_wf)
        .send()
        .await
        .expect("POST /api/workflows with cyclic DAG");
    assert_eq!(cycle_resp.status(), StatusCode::BAD_REQUEST);
    assert!(
        srv.harness
            .db
            .list_workflows()
            .await
            .expect("list workflows")
            .is_empty(),
        "rejected cyclic workflow must not persist"
    );
}
