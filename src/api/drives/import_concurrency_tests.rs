use super::import::{import_existing_sqlite_tree_impl, ImportBenchDbReq};
use super::*;
use crate::api::build_router;
use crate::api::test_support::build_test_api_state;
use crate::models::{AppConfig, DriveRecord, GoogleAccount, GoogleAuthType};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

fn create_external_snapshot_db(
    path: &Path,
    allow_duplicate_drive_ids: bool,
    drives: &[(&str, &str, &str)],
    nodes: &[(&str, &str, &str, &str, i64, i64)],
) {
    let conn = rusqlite::Connection::open(path).expect("create external snapshot db");
    let drive_id_col = if allow_duplicate_drive_ids {
        "drive_id TEXT NOT NULL"
    } else {
        "drive_id TEXT PRIMARY KEY"
    };
    let schema = format!(
        "PRAGMA journal_mode = DELETE;
         CREATE TABLE gd_drives (
             {},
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
        drive_id_col
    );
    conn.execute_batch(&schema)
        .expect("init external snapshot schema");
    for (drive_id, drive_name, tok) in drives {
        conn.execute(
            "INSERT INTO gd_drives (drive_id, drive_name, start_page_token) VALUES (?1, ?2, ?3)",
            rusqlite::params![drive_id, drive_name, tok],
        )
        .expect("insert drive row");
    }
    for (id, drive_id, parent_id, name, is_dir, size) in nodes {
        conn.execute(
            "INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, drive_id, parent_id, name, is_dir, size],
        )
        .expect("insert node row");
    }
}

async fn post_import_bench_db(
    state: ApiState,
    api_token: &str,
    sqlite_path: &str,
    account_id: &str,
) -> StatusCode {
    let app = build_router(state);
    let payload = json!({
        "sqlite_path": sqlite_path,
        "account_id": account_id,
    });
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/drives/import-bench-db")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
                .body(Body::from(payload.to_string()))
                .expect("build import request"),
        )
        .await
        .expect("dispatch import request");
    resp.status()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_retains_blocking_fs_semaphore_across_scan() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let snap_path = state.import_root.join("scan_hold.db");
    create_external_snapshot_db(
        &snap_path,
        false,
        &[("drv-scan", "Scan Drive", "tok-1")],
        &[("n1", "drv-scan", "drv-scan", "movie.mkv", 0, 1024)],
    );

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let sem_in_hook = Arc::clone(&bounded_sem);

    let state_bg = state.clone();
    let handle = tokio::spawn(async move {
        import_existing_sqlite_tree_impl(
            &state_bg,
            ImportBenchDbReq {
                sqlite_path: "scan_hold.db".into(),
                account_id: "acc1".into(),
            },
            Duration::from_secs(5),
            Some(Box::new(move || {
                assert!(
                    sem_in_hook.try_acquire().is_err(),
                    "blocking_fs_semaphore must stay held during SQLite scan"
                );
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            })),
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(2), entered_rx)
        .await
        .expect("import should enter SQLite scan phase")
        .expect("scan entry signal");

    assert!(
        bounded_sem.try_acquire().is_err(),
        "blocking_fs_semaphore must remain unavailable while SQLite scan is in progress"
    );

    release_tx.send(()).unwrap();
    let res = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("import should complete once scan unblocks")
        .unwrap();
    assert!(res.is_ok(), "import should succeed: {:?}", res);
    assert_eq!(bounded_sem.available_permits(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_rejects_duplicate_drive_ids() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    let snap_path = state.import_root.join("dup_drives.db");
    create_external_snapshot_db(
        &snap_path,
        true,
        &[
            ("drv-dup", "Drive One", "tok-1"),
            ("drv-dup", "Drive Two", "tok-2"),
        ],
        &[("n1", "drv-dup", "drv-dup", "video.mkv", 0, 128)],
    );

    let status = tokio::time::timeout(
        Duration::from_secs(2),
        post_import_bench_db(state.clone(), &api_token, "dup_drives.db", "acc1"),
    )
    .await
    .expect("duplicate drive_id import must not deadlock");
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(state.coord.db.list_drives().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_waits_for_maintenance_lock_and_releases_semaphore() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let snap_path = state.import_root.join("maint_lock.db");
    create_external_snapshot_db(
        &snap_path,
        false,
        &[("drv-b", "Drive B", "tok-b"), ("drv-a", "Drive A", "tok-a")],
        &[
            ("na", "drv-a", "drv-a", "a.mkv", 0, 10),
            ("nb", "drv-b", "drv-b", "b.mkv", 0, 20),
        ],
    );

    let held_maint = state
        .coord
        .maintenance_lock_for_drive("drv-a")
        .lock_owned()
        .await;

    let state_bg = state.clone();
    let token_bg = api_token.clone();
    let mut handle = tokio::spawn(async move {
        post_import_bench_db(state_bg, &token_bg, "maint_lock.db", "acc1").await
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut handle)
            .await
            .is_err(),
        "import must block while maintenance_lock_for_drive is held"
    );
    assert!(
        state.coord.db.list_drives().await.unwrap().is_empty(),
        "import must not commit drives before acquiring maintenance_lock_for_drive"
    );
    let free_permit = bounded_sem.try_acquire();
    assert!(
        free_permit.is_ok(),
        "blocking_fs_semaphore must be released before awaiting maintenance_lock_for_drive"
    );
    drop(free_permit);

    drop(held_maint);
    let status = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("import must finish once maintenance_lock_for_drive is released")
        .unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_waits_for_drive_lock_and_releases_semaphore() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let snap_path = state.import_root.join("drive_lock.db");
    create_external_snapshot_db(
        &snap_path,
        false,
        &[("drv-b", "Drive B", "tok-b"), ("drv-a", "Drive A", "tok-a")],
        &[
            ("na", "drv-a", "drv-a", "a.mkv", 0, 10),
            ("nb", "drv-b", "drv-b", "b.mkv", 0, 20),
        ],
    );

    let held_drive = state.coord.lock_for_drive("drv-b").lock_owned().await;

    let state_bg = state.clone();
    let token_bg = api_token.clone();
    let mut handle = tokio::spawn(async move {
        post_import_bench_db(state_bg, &token_bg, "drive_lock.db", "acc1").await
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut handle)
            .await
            .is_err(),
        "import must block while lock_for_drive is held"
    );
    assert!(
        state.coord.db.list_drives().await.unwrap().is_empty(),
        "import must not commit drives before acquiring lock_for_drive"
    );
    let free_permit = bounded_sem.try_acquire();
    assert!(
        free_permit.is_ok(),
        "blocking_fs_semaphore must be released before awaiting lock_for_drive"
    );
    drop(free_permit);

    drop(held_drive);
    let status = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("import must finish once lock_for_drive is released")
        .unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_concurrent_overlapping_imports_no_deadlock() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    let snap_ab = state.import_root.join("snap_ab.db");
    create_external_snapshot_db(
        &snap_ab,
        false,
        &[
            ("drv-a", "Drive A1", "tok-a1"),
            ("drv-z", "Drive Z1", "tok-z1"),
        ],
        &[("n1", "drv-a", "drv-a", "f1.mkv", 0, 10)],
    );
    let snap_za = state.import_root.join("snap_za.db");
    create_external_snapshot_db(
        &snap_za,
        false,
        &[
            ("drv-z", "Drive Z2", "tok-z2"),
            ("drv-a", "Drive A2", "tok-a2"),
        ],
        &[("n2", "drv-z", "drv-z", "f2.mkv", 0, 20)],
    );

    let (s1, s2) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            post_import_bench_db(state.clone(), &api_token, "snap_ab.db", "acc1"),
            post_import_bench_db(state.clone(), &api_token, "snap_za.db", "acc1"),
        )
    })
    .await
    .expect("overlapping multi-drive imports must not AB-BA deadlock");

    assert_eq!(s1, StatusCode::OK);
    assert_eq!(s2, StatusCode::OK);
    assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_times_out_when_semaphore_exhausted() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let res = import_existing_sqlite_tree_impl(
        &state,
        ImportBenchDbReq {
            sqlite_path: "unused.db".into(),
            account_id: "acc1".into(),
        },
        Duration::from_millis(80),
        None,
    )
    .await;

    let (status, _) = res.expect_err("exhausted semaphore should time out");
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);

    drop(held_permit);
    assert_eq!(bounded_sem.available_permits(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_rejects_non_empty_wal_sidecar_and_preserves_target() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Seed an existing target drive to verify failed imports leave target tables unchanged.
    let existing_drive = DriveRecord {
        drive_id: "drv-existing".into(),
        account_id: "acc0".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Existing Target".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok-existing".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    state.coord.db.upsert_drive(&existing_drive).await.unwrap();

    // Create a WAL-mode external snapshot with a multi-dot filename so OsString suffixing
    // is exercised, keeping the connection open so a non-empty -wal sidecar exists.
    let snap_name = "external.v1.db";
    let snap_path = state.import_root.join(snap_name);
    let src_conn = rusqlite::Connection::open(&snap_path).unwrap();
    src_conn
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA wal_autocheckpoint = 0;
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
             );
             INSERT INTO gd_drives (drive_id, drive_name, start_page_token)
                 VALUES ('drv-wal', 'WalDrive', 'tok-wal');
             INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size)
                 VALUES ('n-wal', 'drv-wal', 'drv-wal', 'movie.mkv', 0, 4096);",
        )
        .unwrap();

    let wal_path = sqlite_sidecar_path(&snap_path, "-wal");
    assert!(
        std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) > 0,
        "external snapshot must have a non-empty -wal sidecar before rejection test"
    );

    let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let drives_after_reject = state.coord.db.list_drives().await.unwrap();
    assert_eq!(drives_after_reject.len(), 1);
    assert_eq!(drives_after_reject[0].drive_id, "drv-existing");

    // Once the source snapshot is checkpointed (0-byte -wal), import succeeds.
    let (busy, _, _): (i64, i64, i64) = src_conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(busy, 0);
    assert_eq!(
        std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0),
        0
    );
    drop(src_conn);

    let ok_status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(ok_status, StatusCode::OK);
    assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_import_sqlite_tree_rejects_symlinked_wal_and_shm_sidecars() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    let outside_empty = outside.path().join("outside_empty.bin");
    std::fs::write(&outside_empty, b"").unwrap();

    let cfg = AppConfig::default();
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    let snap_name = "symlink_sidecar.db";
    let snap_path = state.import_root.join(snap_name);
    {
        let src_conn = rusqlite::Connection::open(&snap_path).unwrap();
        src_conn
            .execute_batch(
                "CREATE TABLE gd_drives (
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
                 );
                 INSERT INTO gd_drives (drive_id, drive_name, start_page_token)
                     VALUES ('drv-sym', 'SymDrive', 'tok-sym');
                 INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size)
                     VALUES ('n-sym', 'drv-sym', 'drv-sym', 'clip.mkv', 0, 1024);",
            )
            .unwrap();
    }

    let wal_path = sqlite_sidecar_path(&snap_path, "-wal");
    let shm_path = sqlite_sidecar_path(&snap_path, "-shm");

    // Symlinked -wal pointing to an empty file outside import_root must be rejected.
    symlink(&outside_empty, &wal_path).unwrap();
    let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    std::fs::remove_file(&wal_path).unwrap();

    // Dangling symlinked -wal must also be rejected.
    symlink(outside.path().join("missing.wal"), &wal_path).unwrap();
    let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    std::fs::remove_file(&wal_path).unwrap();

    // Symlinked -shm pointing outside import_root must be rejected.
    symlink(&outside_empty, &shm_path).unwrap();
    let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    std::fs::remove_file(&shm_path).unwrap();

    // Without symlinked sidecars, import succeeds cleanly.
    let ok_status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
    assert_eq!(ok_status, StatusCode::OK);
    assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 1);
}

#[test]
fn test_webhook_grace_state_debug_redacts_previous_secret_and_clamps_channel_id() {
    let mut grace = WebhookGraceState::default();
    grace.record_config_change_at(
        Some("/hooks/v1".to_string()),
        Some("super_secret_token_999".to_string()),
        std::time::Instant::now(),
        WEBHOOK_CONFIG_GRACE_WINDOW,
    );
    let debug_output = format!("{:?}", grace);
    assert!(
        debug_output.contains("[REDACTED]"),
        "Debug output must redact previous_secret: {}",
        debug_output
    );
    assert!(
        !debug_output.contains("super_secret_token_999"),
        "Debug output must never expose raw previous_secret: {}",
        debug_output
    );
    assert!(debug_output.contains("/hooks/v1"));

    let short = "ch_short_123";
    assert_eq!(clamp_log_field(short, 64), short);

    let long_ascii = "a".repeat(80);
    let clamped_ascii = clamp_log_field(&long_ascii, 64);
    assert_eq!(clamped_ascii.len(), 67);
    assert!(clamped_ascii.ends_with("..."));

    let long_utf8 = "网".repeat(70);
    let clamped_utf8 = clamp_log_field(&long_utf8, 64);
    assert_eq!(clamped_utf8.chars().count(), 67);
    assert!(clamped_utf8.ends_with("..."));
}

async fn spawn_mock_watch_stop_server(
    stopped_channels: Arc<Mutex<Vec<(String, String)>>>,
    fail_remote: Arc<std::sync::atomic::AtomicBool>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    use axum::http::StatusCode;
    use axum::routing::post;
    use axum::{Json as AxumJson, Router};
    use std::sync::atomic::Ordering;

    let mock_app = Router::new().route(
        "/drive/v3/channels/stop",
        post(move |AxumJson(payload): AxumJson<serde_json::Value>| {
            let stopped = stopped_channels.clone();
            let fail = fail_remote.clone();
            async move {
                if let (Some(id), Some(res_id)) = (
                    payload.get("id").and_then(|v| v.as_str()),
                    payload.get("resourceId").and_then(|v| v.as_str()),
                ) {
                    stopped.lock().push((id.to_string(), res_id.to_string()));
                }
                if fail.load(Ordering::SeqCst) {
                    StatusCode::INTERNAL_SERVER_ERROR
                } else {
                    StatusCode::NO_CONTENT
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });
    (addr, server_handle)
}

#[tokio::test]
async fn test_delete_drive_endpoint_stops_watch_channel_and_tolerates_remote_failure() {
    use crate::api::build_router;
    use crate::api::test_support::build_test_api_state_with_gdrive_urls;
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tower::ServiceExt;

    let stopped_channels: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let fail_remote = Arc::new(AtomicBool::new(false));
    let (addr, server_handle) =
        spawn_mock_watch_stop_server(stopped_channels.clone(), fail_remote.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "drive-del-token".into();
    cfg.server.block_private_outbound = false;
    let base_url = format!("http://{}", addr);
    let state = build_test_api_state_with_gdrive_urls(tmp.path(), &cfg, &base_url, &base_url);

    let acc = GoogleAccount {
        id: "acc-drv-del".into(),
        name: "Drive Owner".into(),
        email: "owner@example.com".into(),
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
    state.coord.db.upsert_account(&acc).await.unwrap();
    state
        .coord
        .gdrive
        .seed_test_access_token(&acc.id, "mock-token-drive-del");

    let make_drive = |drive_id: &str, ch: &str, res: &str| DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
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
    state
        .coord
        .db
        .upsert_drive(&make_drive("drv-api-1", "ch-api-1", "res-api-1"))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_drive(&make_drive("drv-api-2", "ch-api-2", "res-api-2"))
        .await
        .unwrap();

    let app = build_router(state.clone());

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/drives/drv-api-1")
                .header(header::AUTHORIZATION, "Bearer drive-del-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(state
        .coord
        .db
        .get_drive("drv-api-1")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        *stopped_channels.lock(),
        vec![("ch-api-1".to_string(), "res-api-1".to_string())]
    );

    // Remote stop_watch_channel failure must not block drive deletion.
    fail_remote.store(true, Ordering::SeqCst);
    let resp2 = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/drives/drv-api-2")
                .header(header::AUTHORIZATION, "Bearer drive-del-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert!(state
        .coord
        .db
        .get_drive("drv-api-2")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        *stopped_channels.lock(),
        vec![
            ("ch-api-1".to_string(), "res-api-1".to_string()),
            ("ch-api-2".to_string(), "res-api-2".to_string()),
        ]
    );

    server_handle.abort();
}
