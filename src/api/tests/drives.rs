use super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

fn create_sample_bench_sqlite(
    path: &Path,
    drives: &[(&str, &str, &str)],
    nodes: &[(&str, &str, &str, &str, i64, i64)],
) {
    let conn = rusqlite::Connection::open(path).expect("create sample sqlite");
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE;
         CREATE TABLE gd_drives (
             drive_id TEXT PRIMARY KEY,
             drive_name TEXT NOT NULL,
             start_page_token TEXT NOT NULL
         );
         CREATE TABLE gd_nodes (
             id TEXT NOT NULL,
             drive_id TEXT NOT NULL,
             parent_id TEXT NOT NULL,
             name TEXT NOT NULL,
             is_dir INTEGER NOT NULL,
             size INTEGER NOT NULL
         );",
    )
    .expect("init sample sqlite schema");
    for (drive_id, drive_name, tok) in drives {
        conn.execute(
            "INSERT INTO gd_drives (drive_id, drive_name, start_page_token) VALUES (?1, ?2, ?3)",
            rusqlite::params![drive_id, drive_name, tok],
        )
        .expect("insert drive");
    }
    for (id, drive_id, parent_id, name, is_dir, size) in nodes {
        conn.execute(
            "INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, drive_id, parent_id, name, is_dir, size],
        )
        .expect("insert node");
    }
}

async fn send_import_bench_db_request(
    state: ApiState,
    api_token: &str,
    sqlite_path: &str,
    account_id: &str,
) -> StatusCode {
    let mut app = build_router(state);
    let payload = json!({
        "sqlite_path": sqlite_path,
        "account_id": account_id,
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/drives/import-bench-db")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(payload.to_string()))
        .expect("build import request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("import router call");
    resp.status()
}

#[test]
fn test_resolve_confined_sqlite_import_path() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let import_root = tmp.path().join("imports");
    let sub_dir = import_root.join("snapshots");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let valid_db = sub_dir.join("snap.db");
    let valid_sqlite = import_root.join("snap.sqlite");
    let valid_sqlite3 = import_root.join("snap.SQLITE3");
    let invalid_ext = import_root.join("notes.txt");
    let no_ext = import_root.join("snapshot");
    let outside_db = outside_dir.join("external.db");

    std::fs::write(&valid_db, b"").unwrap();
    std::fs::write(&valid_sqlite, b"").unwrap();
    std::fs::write(&valid_sqlite3, b"").unwrap();
    std::fs::write(&invalid_ext, b"").unwrap();
    std::fs::write(&no_ext, b"").unwrap();
    std::fs::write(&outside_db, b"").unwrap();

    // Valid absolute and relative paths with allowed extensions
    let resolved_abs =
        resolve_confined_sqlite_import_path(&valid_db.to_string_lossy(), &import_root).unwrap();
    assert_eq!(
        resolved_abs,
        crate::path_utils::canonicalize_clean(&valid_db).unwrap()
    );
    assert!(!resolved_abs.to_string_lossy().starts_with(r"\\?\"));
    assert!(!resolved_abs.to_string_lossy().starts_with("//?/"));

    assert_eq!(
        resolve_confined_sqlite_import_path("snapshots/snap.db", &import_root).unwrap(),
        crate::path_utils::canonicalize_clean(&valid_db).unwrap()
    );
    assert_eq!(
        resolve_confined_sqlite_import_path("./snapshots/snap.db", &import_root).unwrap(),
        crate::path_utils::canonicalize_clean(&valid_db).unwrap()
    );
    assert_eq!(
        resolve_confined_sqlite_import_path("snap.sqlite", &import_root).unwrap(),
        crate::path_utils::canonicalize_clean(&valid_sqlite).unwrap()
    );
    assert_eq!(
        resolve_confined_sqlite_import_path("snap.SQLITE3", &import_root).unwrap(),
        crate::path_utils::canonicalize_clean(&valid_sqlite3).unwrap()
    );

    // Reject empty, curdir-only, null byte, traversal, nonexistent, directory, outside, and bad extensions
    assert!(resolve_confined_sqlite_import_path("", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path("   ", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path(".", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path("snap.db\0.txt", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path("../outside/external.db", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path(
        &format!("{}/../outside/external.db", import_root.to_string_lossy()),
        &import_root
    )
    .is_err());
    assert!(resolve_confined_sqlite_import_path(
        &outside_dir.join("missing.db").to_string_lossy(),
        &import_root
    )
    .is_err());
    assert!(
        resolve_confined_sqlite_import_path(&outside_db.to_string_lossy(), &import_root).is_err()
    );
    assert!(resolve_confined_sqlite_import_path("snapshots", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path("notes.txt", &import_root).is_err());
    assert!(resolve_confined_sqlite_import_path("snapshot", &import_root).is_err());

    // Reject symlinks (both escaping root and internal symlinks, plus symlinked parent dirs)
    #[cfg(unix)]
    {
        let symlink_escape = import_root.join("escape.db");
        std::os::unix::fs::symlink(&outside_db, &symlink_escape).unwrap();
        assert!(resolve_confined_sqlite_import_path("escape.db", &import_root).is_err());

        let symlink_inside = import_root.join("alias.db");
        std::os::unix::fs::symlink(&valid_db, &symlink_inside).unwrap();
        assert!(resolve_confined_sqlite_import_path("alias.db", &import_root).is_err());

        let symlink_dir = import_root.join("linked_outside");
        std::os::unix::fs::symlink(&outside_dir, &symlink_dir).unwrap();
        assert!(
            resolve_confined_sqlite_import_path("linked_outside/external.db", &import_root)
                .is_err()
        );
    }
}

#[tokio::test]
async fn test_import_bench_db_confinement_readonly_and_name_validation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let data_dir = tmp.path().join("data");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(&data_dir, &cfg);

    // 1. Nonexistent path outside import root returns 400 and MUST NOT create the file
    let canary_created = outside_dir.join("canary_created.db");
    assert_eq!(
        send_import_bench_db_request(
            state.clone(),
            &api_token,
            &canary_created.to_string_lossy(),
            "verify-acct"
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert!(
        !canary_created.exists(),
        "nonexistent outside path must not be created"
    );

    // 2. Existing SQLite DB outside import root returns 400 and MUST NOT import rows
    let canary_external = outside_dir.join("canary_external.db");
    create_sample_bench_sqlite(
        &canary_external,
        &[("ext-drive", "ExternalDrive", "tok-ext")],
        &[("n-ext", "ext-drive", "ext-drive", "secret.mkv", 0, 1024)],
    );
    assert_eq!(
        send_import_bench_db_request(
            state.clone(),
            &api_token,
            &canary_external.to_string_lossy(),
            "verify-acct"
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert!(
        state.coord.db.list_drives().await.unwrap().is_empty(),
        "external DB rows must not be imported"
    );

    // 3. Symlink escape inside import root returns 400 and MUST NOT import rows
    #[cfg(unix)]
    {
        let symlink_escape = data_dir.join("escape.db");
        std::os::unix::fs::symlink(&canary_external, &symlink_escape).unwrap();
        assert_eq!(
            send_import_bench_db_request(state.clone(), &api_token, "escape.db", "verify-acct")
                .await,
            StatusCode::BAD_REQUEST
        );
        assert!(
            state.coord.db.list_drives().await.unwrap().is_empty(),
            "symlink escape must not import rows"
        );
    }

    // 4. Non-SQLite extension inside import root returns 400
    let wrong_ext = data_dir.join("not_a_db.txt");
    create_sample_bench_sqlite(
        &wrong_ext,
        &[("txt-drive", "TxtDrive", "tok-txt")],
        &[("n-txt", "txt-drive", "txt-drive", "movie.mkv", 0, 100)],
    );
    assert_eq!(
        send_import_bench_db_request(state.clone(), &api_token, "not_a_db.txt", "verify-acct")
            .await,
        StatusCode::BAD_REQUEST
    );
    assert!(state.coord.db.list_drives().await.unwrap().is_empty());

    // 5. Malformed drive_name or node name (empty, '.', '..', NUL/control chars) returns 400 and persists nothing
    let bad_drive_db = data_dir.join("bad_drive.sqlite");
    create_sample_bench_sqlite(
        &bad_drive_db,
        &[("bad-d", "..", "tok-bad")],
        &[("n1", "bad-d", "bad-d", "ok.mkv", 0, 100)],
    );
    assert_eq!(
        send_import_bench_db_request(state.clone(), &api_token, "bad_drive.sqlite", "verify-acct")
            .await,
        StatusCode::BAD_REQUEST
    );
    assert!(state.coord.db.list_drives().await.unwrap().is_empty());

    let bad_node_db = data_dir.join("bad_node.sqlite3");
    create_sample_bench_sqlite(
        &bad_node_db,
        &[("good-d", "GoodDrive", "tok-good")],
        &[
            ("n1", "good-d", "good-d", "valid.mkv", 0, 100),
            ("n2", "good-d", "good-d", "bad\0node.mkv", 0, 100),
        ],
    );
    assert_eq!(
        send_import_bench_db_request(state.clone(), &api_token, "bad_node.sqlite3", "verify-acct")
            .await,
        StatusCode::BAD_REQUEST
    );
    assert!(
        state.coord.db.list_drives().await.unwrap().is_empty(),
        "malformed node name must abort import without partial drive persistence"
    );

    let bad_ctrl_node_db = data_dir.join("bad_ctrl_node.sqlite3");
    create_sample_bench_sqlite(
        &bad_ctrl_node_db,
        &[("good-d2", "GoodDrive2", "tok-good2")],
        &[("n1", "good-d2", "good-d2", "line1\nline2.mkv", 0, 100)],
    );
    assert_eq!(
        send_import_bench_db_request(
            state.clone(),
            &api_token,
            "bad_ctrl_node.sqlite3",
            "verify-acct"
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert!(state.coord.db.list_drives().await.unwrap().is_empty());

    // 6. Valid read-only import inside import root succeeds without creating WAL/SHM sidecars,
    //    preserving exact Drive names (including leading/trailing spaces and literal '/' such as Fate/Zero, AC/DC)
    let valid_db = data_dir.join("valid_snapshot.db");
    create_sample_bench_sqlite(
        &valid_db,
        &[("valid-d", "  MyMediaDrive  ", "tok-123")],
        &[
            ("f1", "valid-d", "valid-d", "Fate/Zero", 1, 0),
            ("n1", "valid-d", "f1", "AC/DC - Live.mkv", 0, 2048),
        ],
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&valid_db).unwrap().permissions();
        perms.set_mode(0o444);
        std::fs::set_permissions(&valid_db, perms).unwrap();
    }
    assert_eq!(
        send_import_bench_db_request(
            state.clone(),
            &api_token,
            "valid_snapshot.db",
            "verify-acct"
        )
        .await,
        StatusCode::OK
    );

    let drives = state.coord.db.list_drives().await.unwrap();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].drive_id, "valid-d");
    assert_eq!(drives[0].drive_name, "  MyMediaDrive  ");
    assert_eq!(drives[0].total_nodes, 2);
    assert_eq!(
        state
            .coord
            .db
            .resolve_node_path("n1")
            .await
            .unwrap()
            .as_deref(),
        Some("/  MyMediaDrive  /Fate\u{FF0F}Zero/AC\u{FF0F}DC - Live.mkv")
    );
    assert!(
        !data_dir.join("valid_snapshot.db-wal").exists(),
        "read-only import must not create WAL sidecar"
    );
    assert!(
        !data_dir.join("valid_snapshot.db-shm").exists(),
        "read-only import must not create SHM sidecar"
    );
}

#[tokio::test]
async fn test_debounce_worker_guard_cleans_up_on_panic_and_respects_disarm() {
    let debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let drive_id = "drive-panic-test".to_string();
    let now = Instant::now();
    debouncer.lock().insert(
        drive_id.clone(),
        DriveDebounceState {
            first_seen: now,
            last_seen: now,
            dirty: true,
            worker_active: true,
        },
    );

    let guard = DebounceWorkerGuard::new(Arc::clone(&debouncer), drive_id.clone());
    let handle = tokio::spawn(async move {
        let _guard = guard;
        panic!("simulated webhook worker panic");
    });
    let join_err = handle.await.expect_err("task should panic");
    assert!(join_err.is_panic());
    assert!(
        !debouncer.lock().contains_key(&drive_id),
        "DebounceWorkerGuard::drop must remove drive_id after worker panic"
    );

    // Verify a subsequent normal exit that disarms does not remove a newly-inserted entry
    debouncer.lock().insert(
        drive_id.clone(),
        DriveDebounceState {
            first_seen: Instant::now(),
            last_seen: Instant::now(),
            dirty: true,
            worker_active: true,
        },
    );
    {
        let mut guard = DebounceWorkerGuard::new(Arc::clone(&debouncer), drive_id.clone());
        guard.disarm();
    }
    assert!(
        debouncer.lock().contains_key(&drive_id),
        "disarmed DebounceWorkerGuard must not remove a replacement entry"
    );
}

#[tokio::test]
async fn test_gd_webhook_debouncer_drains_promptly_on_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("webhook_drain.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.server.debounce_seconds = 60;
    cfg.server.gd_webhook_secret = "wh-secret".to_string();
    db.save_config(&cfg).await.unwrap();

    db.upsert_drive(&DriveRecord {
        drive_id: "drv-wh-1".to_string(),
        account_id: "acc-1".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Webhook Drive".to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".to_string(),
        watch_channel_id: "chan-drain-1".to_string(),
        watch_resource_id: "res-1".to_string(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let webhook_debouncer = Arc::new(Mutex::new(HashMap::new()));
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::clone(&webhook_debouncer),
        webhook_tasks: Arc::clone(&webhook_tasks),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: tmp.path().to_path_buf(),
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
    let mut app = build_router(state);

    // Trigger webhook -> spawns debouncer sleeping for 60s.
    let resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/gd-webhook")
            .header("x-goog-resource-state", "change")
            .header("x-goog-channel-id", "chan-drain-1")
            .header("x-goog-channel-token", "wh-secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(webhook_debouncer.lock().contains_key("drv-wh-1"));
    assert_eq!(webhook_tasks.lock().len(), 1);

    // Trigger shutdown -> debouncer must wake and exit well before 60s, cleaning up map.
    shutdown_tx.send(true).unwrap();
    let mut tasks = std::mem::take(&mut *webhook_tasks.lock());
    tokio::time::timeout(Duration::from_secs(2), async {
        while tasks.join_next().await.is_some() {}
    })
    .await
    .expect("webhook debouncer should exit promptly on shutdown signal");
    assert!(!webhook_debouncer.lock().contains_key("drv-wh-1"));

    // Further webhooks during shutdown are rejected with 503.
    let resp_after = tower::Service::call(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/gd-webhook")
            .header("x-goog-resource-state", "change")
            .header("x-goog-channel-id", "chan-drain-1")
            .header("x-goog-channel-token", "wh-secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(resp_after.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_respects_blocking_fs_semaphore() {
    use tower::ServiceExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let payload = json!({
        "sqlite_path": "../escape.db",
        "account_id": "acc1"
    });
    let mut handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/drives/import-bench-db")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "import_existing_sqlite_tree must wait when blocking_fs_semaphore is exhausted"
    );

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("import_existing_sqlite_tree must complete once permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn test_webhook_grace_state_independent_expiry_and_rate_limited_reject_logging() {
    let mut grace = WebhookGraceState::default();
    let t0 = std::time::Instant::now();
    let ttl = Duration::from_secs(300);

    grace.record_config_change_at(None, Some("secret_v1".to_string()), t0, ttl);
    assert!(grace.matches_grace_secret_at("secret_v1", t0));
    assert!(!grace.matches_grace_secret_at("wrong_secret", t0));
    assert!(!grace.matches_grace_secret_at("", t0));

    // Changing only the path later must preserve the active secret grace entry.
    let t1 = t0 + Duration::from_secs(60);
    grace.record_config_change_at(Some("/hooks/v1".to_string()), None, t1, ttl);
    assert!(grace.matches_grace_secret_at("secret_v1", t1));
    assert!(grace.matches_grace_path_at("/hooks/v1", t1));
    assert!(!grace.matches_grace_path_at("/hooks/other", t1));

    // Secret expires at t0 + ttl while path remains valid until t1 + ttl.
    assert!(!grace.matches_grace_secret_at("secret_v1", t0 + ttl));
    assert!(grace.matches_grace_path_at("/hooks/v1", t0 + ttl));
    assert!(!grace.matches_grace_path_at("/hooks/v1", t1 + ttl));

    let interval = Duration::from_secs(60);
    assert_eq!(grace.should_log_auth_reject_at(t0, interval), Some(0));
    assert_eq!(
        grace.should_log_auth_reject_at(t0 + Duration::from_secs(10), interval),
        None
    );
    assert_eq!(
        grace.should_log_auth_reject_at(t0 + Duration::from_secs(20), interval),
        None
    );
    assert_eq!(
        grace.should_log_auth_reject_at(t0 + interval, interval),
        Some(2)
    );
}

#[tokio::test]
async fn test_gd_webhook_rate_limited_403_warning_log_never_exposes_secrets() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.server.gd_webhook_secret = "super-live-secret-999".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();

    let send_bad = |state: ApiState| async move {
        call_router(
            state,
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("x-goog-channel-id", "chan-bad-1")
                .header("x-goog-channel-token", "attempted-bad-token-777")
                .header("x-goog-resource-state", "change")
                .body(Body::empty())
                .unwrap(),
        )
        .await
    };

    let (st1, _, _) = send_bad(state.clone()).await;
    let (st2, _, _) = send_bad(state.clone()).await;
    let (st3, _, _) = send_bad(state).await;
    assert_eq!(st1, StatusCode::FORBIDDEN);
    assert_eq!(st2, StatusCode::FORBIDDEN);
    assert_eq!(st3, StatusCode::FORBIDDEN);

    let warn_logs: Vec<String> = coord
        .log_ring
        .lock()
        .iter()
        .filter(|e| e.level == "WARN" && e.scope == "GDWebhook")
        .map(|e| e.message.clone())
        .collect();
    assert_eq!(
        warn_logs.len(),
        1,
        "burst of 403 token failures must be rate-limited to a single warning log"
    );
    assert!(warn_logs[0].contains("chan-bad-1"));
    assert!(!warn_logs[0].contains("super-live-secret-999"));
    assert!(!warn_logs[0].contains("attempted-bad-token-777"));
}

#[test]
fn test_legacy_drive_record_json_defaults_to_google_drive_and_redacts_debug() {
    let legacy_json = json!({
        "drive_id": "drv-legacy",
        "account_id": "acc-1",
        "drive_name": "Legacy Drive",
        "is_team_drive": true,
        "start_page_token": "tok-1",
        "watch_channel_id": "",
        "watch_resource_id": "",
        "total_nodes": 10
    });
    let parsed: crate::models::DriveRecord =
        serde_json::from_value(legacy_json).expect("legacy DriveRecord JSON must deserialize");
    assert_eq!(
        parsed.provider_type,
        crate::models::CloudProviderType::GoogleDrive
    );
    assert_eq!(parsed.provider_config_json, "{}");

    let cfg = crate::models::OpenListSourceConfig {
        host: "http://127.0.0.1:5244".to_string(),
        token: "ol-secret-token-xyz".to_string(),
        root_path: "/Media".to_string(),
        password: "ol-secret-password-abc".to_string(),
        qps_limit: 4.0,
        jitter_min_ms: 0,
        jitter_max_ms: 0,
        per_page: 200,
        max_depth: 12,
        force_refresh: false,
        prune_unchanged_dirs: true,
    };
    let dbg = format!("{:?}", cfg);
    assert!(!dbg.contains("ol-secret-token-xyz"));
    assert!(!dbg.contains("ol-secret-password-abc"));
    assert!(dbg.contains("***"));
}

#[tokio::test]
async fn test_openlist_drive_crud_redacts_secrets_and_guards_google_only_endpoints() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    let create_payload = json!({
        "drive_id": "ol-drive-1",
        "drive_name": "My OpenList",
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": "http://127.0.0.1:5244",
            "token": "top-secret-openlist-token",
            "username": "admin",
            "password": "top-secret-openlist-password",
            "root_path": "/Movies",
            "qps": 3
        })).unwrap(),
        "remark": "openlist test"
    });

    let (status, _, body) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(create_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={}", body);
    assert!(!body.contains("top-secret-openlist-token"));
    assert!(!body.contains("top-secret-openlist-password"));

    let (list_status, _, list_body) = call_router(
        state.clone(),
        Request::builder()
            .method("GET")
            .uri("/api/drives")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(list_status, StatusCode::OK);
    assert!(!list_body.contains("top-secret-openlist-token"));
    assert!(!list_body.contains("top-secret-openlist-password"));
    assert!(list_body.contains("ol-drive-1"));

    // Updating with masked "***" preserves stored secrets in SQLite.
    let update_payload = json!({
        "drive_name": "My OpenList Renamed",
        "remark": "updated",
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": "http://127.0.0.1:5244",
            "token": "***",
            "username": "admin",
            "password": "***",
            "root_path": "/Movies",
            "qps_limit": 5.0
        })).unwrap()
    });
    let (upd_status, _, upd_body) = call_router(
        state.clone(),
        Request::builder()
            .method("PUT")
            .uri("/api/drives/ol-drive-1")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(update_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(upd_status, StatusCode::OK, "body={}", upd_body);
    assert!(!upd_body.contains("top-secret-openlist-token"));

    let stored = state
        .coord
        .db
        .get_drive("ol-drive-1")
        .await
        .unwrap()
        .expect("stored drive");
    let stored_cfg = stored.parse_openlist_config().expect("valid openlist cfg");
    assert_eq!(stored_cfg.token, "top-secret-openlist-token");
    assert_eq!(stored_cfg.password, "top-secret-openlist-password");
    assert!((stored_cfg.qps_limit - 5.0).abs() < f64::EPSILON);

    // Google-only incremental endpoint must return 400 for OpenList drives.
    let (inc_status, _, inc_body) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives/ol-drive-1/incremental")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(inc_status, StatusCode::BAD_REQUEST, "body={}", inc_body);

    // Google-only dedupe endpoint must return 400 for OpenList drives.
    let (dedupe_status, _, dedupe_body) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives/ol-drive-1/dedupe/start")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(
        dedupe_status,
        StatusCode::BAD_REQUEST,
        "body={}",
        dedupe_body
    );

    // Google-only recalibrate endpoint must return 400 and never leak secrets for OpenList drives.
    let (recal_status, _, recal_body) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives/ol-drive-1/recalibrate")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(recal_status, StatusCode::BAD_REQUEST, "body={}", recal_body);
    assert!(!recal_body.contains("top-secret-openlist-token"));
    assert!(!recal_body.contains("top-secret-openlist-password"));

    // Changing host origin with masked "***" must NOT preserve secrets across origins.
    let cross_origin_update = json!({
        "drive_name": "My OpenList Renamed",
        "remark": "cross-origin",
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": "http://127.0.0.1:5245",
            "token": "***",
            "password": "***",
            "root_path": "/Movies"
        })).unwrap()
    });
    let (co_status, _, co_body) = call_router(
        state.clone(),
        Request::builder()
            .method("PUT")
            .uri("/api/drives/ol-drive-1")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(cross_origin_update.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(co_status, StatusCode::OK, "body={}", co_body);
    let stored_after_co = state
        .coord
        .db
        .get_drive("ol-drive-1")
        .await
        .unwrap()
        .unwrap();
    let cfg_after_co = stored_after_co.parse_openlist_config().unwrap();
    assert!(cfg_after_co.token.is_empty());
    assert!(cfg_after_co.password.is_empty());

    // Attempting to switch an existing OpenList drive to GoogleDrive must return 400.
    let switch_type_payload = json!({
        "drive_name": "Switch Type",
        "remark": "",
        "provider_type": "google_drive"
    });
    let (sw_status, _, sw_body) = call_router(
        state.clone(),
        Request::builder()
            .method("PUT")
            .uri("/api/drives/ol-drive-1")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(switch_type_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(sw_status, StatusCode::BAD_REQUEST, "body={}", sw_body);

    // Updating an existing Google Drive with provider_config_json: "{}" must succeed.
    let gd_create = json!({
        "drive_id": "gd-drive-1",
        "account_id": "acc-1",
        "drive_name": "GD Drive",
        "remark": "initial"
    });
    let (gd_st, _, gd_body) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(gd_create.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(gd_st, StatusCode::OK, "body={}", gd_body);

    let gd_update = json!({
        "remark": "updated remark",
        "provider_config_json": "{}"
    });
    let (gd_upd_st, _, gd_upd_body) = call_router(
        state.clone(),
        Request::builder()
            .method("PUT")
            .uri("/api/drives/gd-drive-1")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(gd_update.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(gd_upd_st, StatusCode::OK, "body={}", gd_upd_body);

    // Running an OpenList task in incremental_api mode must return 400.
    let task = crate::models::SyncTask {
        id: "task-ol-inc".to_string(),
        name: "OpenList Task".to_string(),
        drive_id: "ol-drive-1".to_string(),
        ..Default::default()
    };
    state.coord.db.upsert_task(&task).await.unwrap();
    let (run_st, _, run_body) = call_router(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/tasks/task-ol-inc/run")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(json!({ "mode": "incremental_api" }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(run_st, StatusCode::BAD_REQUEST, "body={}", run_body);
}

#[tokio::test]
async fn test_post_drives_test_source_handles_success_auth_failure_and_missing_root() {
    use axum::{routing::post, Json as AxumJson, Router};

    async fn mock_fs_list(
        headers: axum::http::HeaderMap,
        AxumJson(payload): AxumJson<serde_json::Value>,
    ) -> AxumJson<serde_json::Value> {
        let auth = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth != "valid-openlist-token" {
            return AxumJson(json!({
                "code": 401,
                "message": "unauthorized",
                "data": null
            }));
        }
        let path = payload.get("path").and_then(|v| v.as_str()).unwrap_or("/");
        if path == "/Missing" {
            return AxumJson(json!({
                "code": 500,
                "message": "object not found",
                "data": null
            }));
        }
        AxumJson(json!({
            "code": 200,
            "message": "success",
            "data": {
                "content": [
                    { "name": "Film.mkv", "size": 100, "is_dir": false, "modified": "2026-01-01T00:00:00Z" }
                ],
                "total": 1
            }
        }))
    }

    let mock_app = Router::new()
        .route(
            "/api/public/settings",
            axum::routing::get(|| async {
                AxumJson(json!({
                    "code": 200,
                    "message": "success",
                    "data": { "version": "v3.40.0" }
                }))
            }),
        )
        .route("/api/fs/list", post(mock_fs_list));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, mock_app).await.unwrap();
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);
    let host = format!("http://{}", addr);

    // Success case
    let ok_payload = json!({
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": host,
            "token": "valid-openlist-token",
            "root_path": "/Media"
        })).unwrap()
    });
    let (st_ok, _, body_ok) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives/test-source")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(ok_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK, "body={}", body_ok);
    let parsed_ok: serde_json::Value = serde_json::from_str(&body_ok).unwrap();
    assert_eq!(parsed_ok["ok"], json!(true));
    assert_eq!(parsed_ok["sample_entries"], json!(1));

    // Auth failure case (401 from OpenList)
    let bad_auth_payload = json!({
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": host,
            "token": "wrong-secret-token-999",
            "root_path": "/Media"
        })).unwrap()
    });
    let (st_auth, _, body_auth) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/drives/test-source")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(bad_auth_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(st_auth, StatusCode::BAD_REQUEST, "body={}", body_auth);
    assert!(!body_auth.contains("wrong-secret-token-999"));

    // Missing root_path case
    let missing_root_payload = json!({
        "provider_type": "openlist",
        "provider_config_json": serde_json::to_string(&json!({
            "host": host,
            "token": "valid-openlist-token",
            "root_path": "/Missing"
        })).unwrap()
    });
    let (st_miss, _, body_miss) = call_router(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/drives/test-source")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(missing_root_payload.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(st_miss, StatusCode::BAD_REQUEST, "body={}", body_miss);

    server.abort();
}

#[tokio::test]
async fn test_openlist_and_drive_http_error_boundaries() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = true;
    let token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Google Drive creation without drive_id or account_id returns 422 Unprocessable Entity.
    let (st_422, _, body_422) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/drives",
            Some(&token),
            json!({
                "drive_id": "",
                "account_id": "",
                "drive_name": "Missing Ids"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st_422, StatusCode::UNPROCESSABLE_ENTITY, "body={body_422}");

    // Missing required drive_name field triggers Axum JSON deserialization 422.
    let (st_missing_name, _, body_missing_name) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/drives",
            Some(&token),
            json!({
                "provider_type": "openlist",
                "provider_config_json": r#"{"host":"https://example.com"}"#
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(
        st_missing_name,
        StatusCode::UNPROCESSABLE_ENTITY,
        "body={body_missing_name}"
    );

    // OpenList creation with empty host, malformed config JSON, or SSRF private host returns 400.
    for (label, payload) in [
        (
            "empty host",
            json!({
                "drive_name": "OL Empty",
                "provider_type": "openlist",
                "provider_config_json": r#"{"host":"   "}"#
            })
            .to_string(),
        ),
        (
            "malformed provider_config_json",
            json!({
                "drive_name": "OL Bad Json",
                "provider_type": "openlist",
                "provider_config_json": "{broken-json"
            })
            .to_string(),
        ),
        (
            "private loopback SSRF host",
            json!({
                "drive_name": "OL SSRF",
                "provider_type": "openlist",
                "provider_config_json": r#"{"host":"http://127.0.0.1:5244","token":"tok"}"#
            })
            .to_string(),
        ),
        ("malformed request body", "{not-json".to_string()),
    ] {
        let (st, _, body) = call_router(
            state.clone(),
            build_json_request("POST", "/api/drives", Some(&token), payload),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "case={label} body={body}");
    }

    // POST /api/drives/test-source rejects malformed JSON and SSRF hosts with 400.
    for (label, payload) in [
        (
            "malformed provider_config_json",
            json!({
                "provider_type": "openlist",
                "provider_config_json": "{bad"
            })
            .to_string(),
        ),
        (
            "ssrf loopback host",
            json!({
                "provider_type": "openlist",
                "provider_config_json": r#"{"host":"http://127.0.0.1:5244","token":"tok"}"#
            })
            .to_string(),
        ),
    ] {
        let (st, _, body) = call_router(
            state.clone(),
            build_json_request("POST", "/api/drives/test-source", Some(&token), payload),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "case={label} body={body}");
    }

    // POST /api/drives/test-source for google_drive returns 200 guidance payload.
    let (st_gd, _, body_gd) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/drives/test-source",
            Some(&token),
            json!({
                "provider_type": "google_drive",
                "drive_id": "gd-1"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st_gd, StatusCode::OK, "body={body_gd}");
    let gd_json: serde_json::Value = serde_json::from_str(&body_gd).unwrap();
    assert_eq!(gd_json["ok"], true);
    assert_eq!(gd_json["provider_type"], "google_drive");

    // Missing drive IDs return 404 Not Found on update, recalibrate, and dedupe endpoints.
    for (method, uri, body) in [
        ("PUT", "/api/drives/no-such-drive", r#"{"remark":"x"}"#),
        ("POST", "/api/drives/no-such-drive/recalibrate", "{}"),
        ("POST", "/api/drives/no-such-drive/dedupe", "{}"),
    ] {
        let (st, _, resp_body) = call_router(
            state.clone(),
            build_json_request(method, uri, Some(&token), body),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{method} {uri} body={resp_body}");
    }

    state.coord.shutdown_log_writer().await;
}
