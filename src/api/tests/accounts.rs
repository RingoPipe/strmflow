use crate::api::test_support::*;
use crate::api::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;

#[tokio::test]
async fn test_import_sa_rejects_untrusted_token_uri_and_accepts_trusted() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "sa-import-admin-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let pem = crate::gdrive::test_sa_private_key_pem();

    // 1. Disallowed token_uri values (loopback, private IP, cloud metadata, non-Google) must return 400
    for bad_uri in [
        "http://127.0.0.1:8080/token",
        "https://127.0.0.1/token",
        "http://10.0.0.1/token",
        "http://192.168.1.50/token",
        "http://169.254.169.254/latest/meta-data/",
        "https://metadata.google.internal/computeMetadata/v1/",
        "https://evil.example.com/token",
    ] {
        let sa_json = json!({
            "client_email": "bad-sa@demo.iam.gserviceaccount.com",
            "private_key": pem,
            "project_id": "proj-bad",
            "token_uri": bad_uri,
        })
        .to_string();
        let payload = json!({ "sa_json_text": sa_json });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/accounts/import-sa")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer sa-import-admin-token")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "POST /api/accounts/import-sa must reject token_uri '{}'",
            bad_uri
        );
    }
    assert!(
        state.coord.db.list_accounts().await.unwrap().is_empty(),
        "rejected SA imports must not persist any accounts"
    );

    // 2. Empty and trusted Google OAuth token_uri values must succeed
    let trusted_batch = json!([
        {
            "client_email": "sa-empty@demo.iam.gserviceaccount.com",
            "private_key": pem,
            "project_id": "proj-ok",
            "token_uri": ""
        },
        {
            "client_email": "sa-oauth2@demo.iam.gserviceaccount.com",
            "private_key": pem,
            "project_id": "proj-ok",
            "token_uri": "https://oauth2.googleapis.com/token"
        },
        {
            "client_email": "sa-legacy@demo.iam.gserviceaccount.com",
            "private_key": pem,
            "project_id": "proj-ok",
            "token_uri": "https://accounts.google.com/o/oauth2/token"
        }
    ])
    .to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/import-sa")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer sa-import-admin-token")
                .body(Body::from(
                    json!({ "sa_json_text": trusted_batch }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    assert_eq!(body["created"], 3);
    assert_eq!(state.coord.db.list_accounts().await.unwrap().len(), 3);
}

#[tokio::test]
async fn test_import_service_accounts_atomic_rollback_and_cache_invalidation() {
    use tempfile::TempDir;
    use tower::ServiceExt;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "sa-import-test-token".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    let valid_pem = crate::gdrive::test_sa_private_key_pem().to_string();

    // Seed an existing SA and prime its in-memory gdrive token cache.
    let existing_sa = GoogleAccount {
        id: "sa-existing-1".to_string(),
        name: "Existing SA".to_string(),
        email: "existing@demo.iam.gserviceaccount.com".to_string(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: "cid-old".to_string(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: valid_pem.clone(),
        sa_project_id: "proj-1".to_string(),
        sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&existing_sa).await.unwrap();
    state
        .coord
        .gdrive
        .seed_test_access_token(&existing_sa.id, "tok-before-import");
    assert!(state.coord.gdrive.has_cached_access_token(&existing_sa.id));

    let app = build_router(state.clone());

    // 1. Validation failure on the 2nd item must NOT persist item #1 or invalidate cache.
    let bad_batch = serde_json::json!([
        {
            "client_email": "existing@demo.iam.gserviceaccount.com",
            "private_key": valid_pem,
            "project_id": "proj-1",
            "client_id": "cid-updated",
            "token_uri": "https://oauth2.googleapis.com/token"
        },
        {
            "client_email": "broken@demo.iam.gserviceaccount.com",
            "private_key": "-----BEGIN PRIVATE KEY-----\nNOT_VALID\n-----END PRIVATE KEY-----",
            "project_id": "proj-1",
            "client_id": "cid-broken",
            "token_uri": "https://oauth2.googleapis.com/token"
        }
    ]);
    let req = Request::builder()
        .method("POST")
        .uri("/api/accounts/import-sa")
        .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({
                "sa_json_text": bad_batch.to_string(),
                "new_pool_name": "ShouldNotExist"
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert!(
        state.coord.gdrive.has_cached_access_token(&existing_sa.id),
        "cache must not be invalidated when validation fails"
    );
    let accts_after_val_fail = state.coord.db.list_accounts().await.unwrap();
    assert_eq!(accts_after_val_fail.len(), 1);
    assert_eq!(accts_after_val_fail[0].client_id, "cid-old");
    assert!(state.coord.db.list_pools().await.unwrap().is_empty());

    // 2. Write failure during pool creation must roll back ALL account writes atomically.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_pool_insert BEFORE INSERT ON gd_account_pools
             BEGIN
                 SELECT RAISE(ABORT, 'injected_pool_insert_fail');
             END;",
        )
        .unwrap();
    }
    let good_batch = serde_json::json!([
        {
            "client_email": "existing@demo.iam.gserviceaccount.com",
            "private_key": valid_pem,
            "project_id": "proj-1",
            "client_id": "cid-updated",
            "token_uri": "https://oauth2.googleapis.com/token"
        },
        {
            "client_email": "new-sa@demo.iam.gserviceaccount.com",
            "private_key": valid_pem,
            "project_id": "proj-1",
            "client_id": "cid-new",
            "token_uri": "https://oauth2.googleapis.com/token"
        }
    ]);
    let req = Request::builder()
        .method("POST")
        .uri("/api/accounts/import-sa")
        .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({
                "sa_json_text": good_batch.to_string(),
                "new_pool_name": "RollbackPool"
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        state.coord.gdrive.has_cached_access_token(&existing_sa.id),
        "cache must not be invalidated when DB transaction rolls back"
    );
    let accts_after_tx_fail = state.coord.db.list_accounts().await.unwrap();
    assert_eq!(accts_after_tx_fail.len(), 1);
    assert_eq!(accts_after_tx_fail[0].client_id, "cid-old");

    // Drop trigger and verify successful atomic commit + cache invalidation.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute_batch("DROP TRIGGER fail_pool_insert;")
            .unwrap();
    }
    let req = Request::builder()
        .method("POST")
        .uri("/api/accounts/import-sa")
        .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({
                "sa_json_text": good_batch.to_string(),
                "new_pool_name": "CommittedPool"
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    assert_eq!(body["created"], 1);
    assert_eq!(body["updated"], 1);
    assert_eq!(body["account_ids"].as_array().unwrap().len(), 2);
    assert!(body["pool_id"].as_str().unwrap().starts_with("pool-"));
    assert!(
        !state.coord.gdrive.has_cached_access_token(&existing_sa.id),
        "existing SA cache must be invalidated after commit"
    );
    let accts_after_ok = state.coord.db.list_accounts().await.unwrap();
    assert_eq!(accts_after_ok.len(), 2);
    let pools_after_ok = state.coord.db.list_pools().await.unwrap();
    assert_eq!(pools_after_ok.len(), 1);
    assert_eq!(pools_after_ok[0].account_ids.len(), 2);
}

#[tokio::test]
async fn test_cleanup_invalid_accounts_atomic_rollback_and_cache_invalidation() {
    use tempfile::TempDir;
    use tower::ServiceExt;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "sa-cleanup-test-token".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    let mk_sa = |id: &str, name: &str| GoogleAccount {
        id: id.to_string(),
        name: name.to_string(),
        email: format!("{}@demo.iam.gserviceaccount.com", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: "proj-clean".to_string(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };

    for (id, name) in [
        ("sa-bound", "Bound SA"),
        ("sa-del-1", "Delete SA 1"),
        ("sa-del-2", "Delete SA 2"),
    ] {
        state
            .coord
            .db
            .upsert_account(&mk_sa(id, name))
            .await
            .unwrap();
        state
            .coord
            .gdrive
            .seed_test_access_token(id, &format!("tok-{}", id));
    }

    state
        .coord
        .db
        .upsert_drive(&DriveRecord {
            drive_id: "drv-bound-1".to_string(),
            account_id: "sa-bound".to_string(),
            drive_name: "BoundDrive".to_string(),
            is_team_drive: true,
            start_page_token: "1".to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            remark: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".to_string(),
            pull_concurrency: 0,
            pull_calibrated_at: None,
            watch_account_id: "sa-del-1".to_string(),
            pull_stream_cap: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .await
        .unwrap();

    state
        .coord
        .db
        .upsert_pool(&AccountPool {
            id: "pool-clean-1".to_string(),
            name: "CleanPool".to_string(),
            description: String::new(),
            account_ids: vec![
                "sa-bound".to_string(),
                "sa-del-1".to_string(),
                "sa-del-2".to_string(),
                "sa-dangling".to_string(),
            ],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        })
        .await
        .unwrap();

    let app = build_router(state.clone());

    // 1. Inject failure on pool update -> all account deletions must roll back atomically.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_pool_update BEFORE UPDATE ON gd_account_pools
             BEGIN
                 SELECT RAISE(ABORT, 'injected_pool_update_fail');
             END;",
        )
        .unwrap();
    }
    let payload = serde_json::json!({
        "mode": "delete_accounts",
        "account_ids": ["sa-bound", "sa-del-1", "sa-del-2"],
        "prune_dangling_refs": true,
        "allow_bound_drives": false
    })
    .to_string();

    let req = Request::builder()
        .method("POST")
        .uri("/api/accounts/cleanup-invalid")
        .header(header::AUTHORIZATION, "Bearer sa-cleanup-test-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.clone()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.coord.db.list_accounts().await.unwrap().len(), 3);
    assert!(state.coord.gdrive.has_cached_access_token("sa-del-1"));
    assert!(state.coord.gdrive.has_cached_access_token("sa-del-2"));
    assert!(state.coord.gdrive.has_cached_access_token("sa-bound"));

    // 2. Drop trigger and run cleanup -> commits atomically, preserves exact counts, invalidates deleted caches.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute_batch("DROP TRIGGER fail_pool_update;")
            .unwrap();
    }
    let req = Request::builder()
        .method("POST")
        .uri("/api/accounts/cleanup-invalid")
        .header(header::AUTHORIZATION, "Bearer sa-cleanup-test-token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["deleted_count"], 2);
    assert_eq!(body["dangling_pruned"], 1);
    assert_eq!(body["skipped_bound"].as_array().unwrap().len(), 1);
    assert_eq!(body["skipped_bound"][0]["account_id"], "sa-bound");

    let remaining_accts = state.coord.db.list_accounts().await.unwrap();
    assert_eq!(remaining_accts.len(), 1);
    assert_eq!(remaining_accts[0].id, "sa-bound");
    let pool = state
        .coord
        .db
        .get_pool("pool-clean-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pool.account_ids, vec!["sa-bound".to_string()]);
    let drv = state
        .coord
        .db
        .get_drive("drv-bound-1")
        .await
        .unwrap()
        .unwrap();
    assert!(drv.watch_account_id.is_empty());

    assert!(!state.coord.gdrive.has_cached_access_token("sa-del-1"));
    assert!(!state.coord.gdrive.has_cached_access_token("sa-del-2"));
    assert!(state.coord.gdrive.has_cached_access_token("sa-bound"));
}

#[tokio::test]
async fn test_http_import_rclone_auth_csrf_and_handler() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("RcloneImportPass-001!");
    cfg.auth.api_token = "rclone-import-token-001".to_string();

    // Point Google OAuth/Drive endpoints at a closed local port so fetch_account_email stays offline.
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    let closed_base = format!("http://127.0.0.1:{}", closed_port);

    let state = build_test_api_state(tmp.path(), &cfg);
    state
        .coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", closed_base));
    state.coord.gdrive.set_test_drive_api_base(closed_base);
    let app = build_router(state);

    let payload = json!({
        "rclone_conf": "[gd_demo]\ntype = drive\nclient_id = cid-demo\nclient_secret = csec-demo\ntoken = {\"refresh_token\":\"1//demo-refresh\"}\nteam_drive = 0ADemoDriveId\n",
        "read_only_lock": true,
        "auto_add_team_drives": true
    })
    .to_string();

    // Unauthenticated -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/import-rclone")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Cookie-authenticated cross-origin -> 403 CSRF
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"RcloneImportPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let cookie_pair = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let csrf_fail = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/import-rclone")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::COOKIE, &cookie_pair)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(csrf_fail.status(), StatusCode::FORBIDDEN);

    // Authenticated with empty/invalid rclone_conf -> 400
    let invalid_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/import-rclone")
                .header(header::AUTHORIZATION, "Bearer rclone-import-token-001")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"rclone_conf":"   "}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_resp.status(), StatusCode::BAD_REQUEST);

    // Authenticated with valid rclone_conf (same-origin cookie) -> 200 OK
    let ok_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/import-rclone")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let body = read_json_body(ok_resp).await;
    assert_eq!(body["accounts_added"], 1);
    assert_eq!(body["drives_added"], 1);
}

#[tokio::test]
async fn test_upsert_account_preserves_read_only_lock_when_omitted() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "upsert-lock-test-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    let unlocked_oauth = GoogleAccount {
        id: "acc-unlocked-1".into(),
        name: "RW OAuth".into(),
        email: "rw@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid-1".into(),
        client_secret: "csec-1".into(),
        refresh_token: "rtok-1".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: "https://www.googleapis.com/auth/drive".into(),
        qps_limit: Some(5.0),
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    state
        .coord
        .db
        .upsert_account(&unlocked_oauth)
        .await
        .expect("seed unlocked account");

    let app = build_router(state.clone());

    // Omitting read_only_lock on update must preserve existing false value.
    let omit_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts")
                .header(header::AUTHORIZATION, "Bearer upsert-lock-test-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "acc-unlocked-1",
                        "name": "RW OAuth Renamed",
                        "auth_type": "oauth",
                        "qps_limit": 9.0,
                        "enabled": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(omit_resp.status(), StatusCode::OK);
    let stored_after_omit = state
        .coord
        .db
        .get_account("acc-unlocked-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored_after_omit.name, "RW OAuth Renamed");
    assert_eq!(stored_after_omit.qps_limit, Some(9.0));
    assert!(!stored_after_omit.read_only_lock);

    // Explicit read_only_lock=true still re-locks the account when requested.
    let lock_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts")
                .header(header::AUTHORIZATION, "Bearer upsert-lock-test-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "acc-unlocked-1",
                        "name": "RW OAuth Locked",
                        "auth_type": "oauth",
                        "enabled": true,
                        "read_only_lock": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lock_resp.status(), StatusCode::OK);
    let stored_after_lock = state
        .coord
        .db
        .get_account("acc-unlocked-1")
        .await
        .unwrap()
        .unwrap();
    assert!(stored_after_lock.read_only_lock);

    // Creating a new manual account without read_only_lock defaults to read-only (true).
    let create_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts")
                .header(header::AUTHORIZATION, "Bearer upsert-lock-test-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "New Default Locked",
                        "client_id": "cid-new",
                        "client_secret": "csec-new",
                        "refresh_token": "rtok-new"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created_body = read_json_body(create_resp).await;
    assert_eq!(created_body["read_only_lock"].as_bool(), Some(true));
}

#[tokio::test]
async fn test_delete_account_and_cleanup_invalid_stop_watches_and_invalidate_cache() {
    use axum::routing::post;
    use axum::Json as AxumJson;
    use axum::Router;
    use parking_lot::Mutex;
    use std::sync::Arc;
    use tower::ServiceExt;

    let stopped_channels: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let stopped_clone = stopped_channels.clone();
    let mock_app = Router::new().route(
        "/drive/v3/channels/stop",
        post(move |AxumJson(payload): AxumJson<serde_json::Value>| {
            let stopped = stopped_clone.clone();
            async move {
                if let (Some(id), Some(res_id)) = (
                    payload.get("id").and_then(|v| v.as_str()),
                    payload.get("resourceId").and_then(|v| v.as_str()),
                ) {
                    stopped.lock().push((id.to_string(), res_id.to_string()));
                }
                StatusCode::NO_CONTENT
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "acc-del-watch-token".into();
    cfg.server.block_private_outbound = false;
    let base_url = format!("http://{}", addr);
    let state = build_test_api_state_with_gdrive_urls(tmp.path(), &cfg, &base_url, &base_url);

    let make_acc = |id: &str| GoogleAccount {
        id: id.into(),
        name: format!("Acc {}", id),
        email: format!("{}@example.com", id),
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
        read_only_lock: false,
        created_at: Utc::now(),
    };
    let make_drive = |drive_id: &str, acc_id: &str, ch: &str, res: &str| DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc_id.into(),
        watch_account_id: String::new(),
        drive_name: format!("Drive {}", drive_id),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: ch.into(),
        watch_resource_id: res.into(),
        watch_expiration: Some(1_900_000_000_000),
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        remark: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_calibrated_at: None,
        pull_stream_cap: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };

    let acc_direct = make_acc("acc-direct-del");
    let acc_cleanup = make_acc("acc-cleanup-del");
    state.coord.db.upsert_account(&acc_direct).await.unwrap();
    state.coord.db.upsert_account(&acc_cleanup).await.unwrap();
    state
        .coord
        .gdrive
        .seed_test_access_token(&acc_direct.id, "tok-direct");
    state
        .coord
        .gdrive
        .seed_test_access_token(&acc_cleanup.id, "tok-cleanup");
    state
        .coord
        .db
        .upsert_drive(&make_drive(
            "drv-direct",
            &acc_direct.id,
            "ch-direct",
            "res-direct",
        ))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_drive(&make_drive(
            "drv-cleanup",
            &acc_cleanup.id,
            "ch-cleanup",
            "res-cleanup",
        ))
        .await
        .unwrap();

    let app = build_router(state.clone());

    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/accounts/acc-direct-del")
                .header(header::AUTHORIZATION, "Bearer acc-del-watch-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert!(state
        .coord
        .db
        .get_account("acc-direct-del")
        .await
        .unwrap()
        .is_none());
    assert!(
        !state.coord.gdrive.has_cached_access_token("acc-direct-del"),
        "DELETE /accounts/:id must invalidate cached access token"
    );
    let drv_direct = state
        .coord
        .db
        .get_drive("drv-direct")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(drv_direct.account_id, "");
    assert_eq!(drv_direct.watch_channel_id, "");
    assert_eq!(drv_direct.watch_resource_id, "");
    assert_eq!(drv_direct.watch_expiration, None);

    let cleanup_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::AUTHORIZATION, "Bearer acc-del-watch-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "account_ids": ["acc-cleanup-del"],
                        "mode": "delete_accounts",
                        "allow_bound_drives": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cleanup_resp.status(), StatusCode::OK);
    let cleanup_body = read_json_body(cleanup_resp).await;
    assert_eq!(cleanup_body["deleted_count"], 1);
    assert!(
        !state
            .coord
            .gdrive
            .has_cached_access_token("acc-cleanup-del"),
        "cleanup-invalid must invalidate cached access token"
    );
    let drv_cleanup = state
        .coord
        .db
        .get_drive("drv-cleanup")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(drv_cleanup.account_id, "");
    assert_eq!(drv_cleanup.watch_channel_id, "");
    assert_eq!(drv_cleanup.watch_resource_id, "");
    assert_eq!(drv_cleanup.watch_expiration, None);

    assert_eq!(
        *stopped_channels.lock(),
        vec![
            ("ch-direct".to_string(), "res-direct".to_string()),
            ("ch-cleanup".to_string(), "res-cleanup".to_string()),
        ]
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_accounts_cleanup_validation_remove_from_pool_and_redaction() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();
    let acc1 = GoogleAccount {
        id: "acc-redacted-1".to_string(),
        name: "Account One".to_string(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid-1".to_string(),
        client_secret: "top-secret-client".to_string(),
        refresh_token: "top-secret-refresh".to_string(),
        sa_private_key: String::new(),
        sa_token_uri: String::new(),
        sa_project_id: String::new(),
        email: "one@example.com".to_string(),
        oauth_scopes: String::new(),
        qps_limit: Some(5.0),
        enabled: true,
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    };
    let acc2 = GoogleAccount {
        id: "acc-redacted-2".to_string(),
        name: "Account Two".to_string(),
        ..acc1.clone()
    };
    db.upsert_account(&acc1).await.unwrap();
    db.upsert_account(&acc2).await.unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool-clean-1".to_string(),
        name: "Pool Clean".to_string(),
        description: String::new(),
        account_ids: vec![
            "acc-redacted-1".to_string(),
            "acc-redacted-2".to_string(),
            "dangling-acc-id".to_string(),
        ],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 60,
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/accounts")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let listed = read_json_body(list_resp).await;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    for item in listed.as_array().unwrap() {
        assert_ne!(item["client_secret"], "top-secret-client");
        assert_ne!(item["refresh_token"], "top-secret-refresh");
    }

    let health_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/accounts/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    assert_eq!(
        read_json_body(health_resp).await.as_array().unwrap().len(),
        2
    );

    let reset_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/acc-redacted-1/reset-health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reset_resp.status(), StatusCode::OK);
    assert_eq!(read_json_body(reset_resp).await["ok"], true);

    let discover_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/no-such-account/discover-drives")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(discover_missing.status(), StatusCode::NOT_FOUND);

    let bad_mode = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "mode": "unsupported_mode", "account_ids": ["acc-redacted-1"] })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_mode.status(), StatusCode::BAD_REQUEST);

    let missing_pool_id = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "mode": "remove_from_pool", "pool_id": "   ", "account_ids": ["acc-redacted-1"] })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_pool_id.status(), StatusCode::BAD_REQUEST);

    let unknown_pool = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "mode": "remove_from_pool", "pool_id": "no-such-pool", "account_ids": ["acc-redacted-1"] })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unknown_pool.status(), StatusCode::NOT_FOUND);

    let remove_ok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "mode": "remove_from_pool",
                        "pool_id": "pool-clean-1",
                        "account_ids": [" acc-redacted-1 "],
                        "prune_dangling_refs": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(remove_ok.status(), StatusCode::OK);
    let body = read_json_body(remove_ok).await;
    assert_eq!(body["removed_from_pool"], 1);
    assert_eq!(body["dangling_pruned"], 1);
    let updated_pool = db.get_pool("pool-clean-1").await.unwrap().unwrap();
    assert_eq!(updated_pool.account_ids, vec!["acc-redacted-2".to_string()]);
}

#[tokio::test]
async fn test_account_http_malformed_payload_and_delete_boundaries() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    for uri in [
        "/api/accounts",
        "/api/accounts/audit",
        "/api/accounts/cleanup-invalid",
    ] {
        let resp = app
            .clone()
            .oneshot(build_json_request(
                "POST",
                uri,
                Some(&token),
                "{malformed-json",
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "uri={uri}");
    }

    // Deleting a non-existent account is idempotent and returns 200 OK.
    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/accounts/non-existent-account")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(read_json_body(del_resp).await["ok"], true);
}

#[tokio::test]
async fn test_account_endpoints_enforce_batch_size_bounds() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    let too_many_cleanup: Vec<String> = (0..5_001).map(|i| format!("acc-{}", i)).collect();
    let cleanup_resp = app
        .clone()
        .oneshot(build_json_request(
            "POST",
            "/api/accounts/cleanup-invalid",
            Some(&token),
            json!({
                "account_ids": too_many_cleanup,
                "mode": "delete_accounts"
            })
            .to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(cleanup_resp.status(), StatusCode::BAD_REQUEST);

    let mut huge_rclone = String::new();
    for i in 0..501 {
        huge_rclone.push_str(&format!("[remote-{}]\ntype = drive\n", i));
    }
    let rclone_resp = app
        .clone()
        .oneshot(build_json_request(
            "POST",
            "/api/accounts/import-rclone",
            Some(&token),
            json!({ "rclone_conf": huge_rclone }).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(rclone_resp.status(), StatusCode::BAD_REQUEST);

    let too_many_drives: Vec<String> = (0..501).map(|i| format!("td-{}", i)).collect();
    let roles_resp = app
        .oneshot(build_json_request(
            "POST",
            "/api/accounts/acc-1/drive-roles",
            Some(&token),
            json!({
                "admin_account_id": "admin-1",
                "drive_ids": too_many_drives,
                "role": "reader"
            })
            .to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(roles_resp.status(), StatusCode::BAD_REQUEST);
}
