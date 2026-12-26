use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_sync_all_semaphore_bounds_concurrent_fanout() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let sem = Arc::new(tokio::sync::Semaphore::new(
        SYNC_ALL_INCREMENTAL_CONCURRENCY,
    ));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::new();
    for _ in 0..32 {
        let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
        let in_flight = Arc::clone(&in_flight);
        let max_seen = Arc::clone(&max_seen);
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(cur, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            in_flight.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    assert!(
        max_seen.load(Ordering::SeqCst) <= SYNC_ALL_INCREMENTAL_CONCURRENCY,
        "concurrent fan-out must not exceed SYNC_ALL_INCREMENTAL_CONCURRENCY"
    );
    assert_eq!(in_flight.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn test_action_rclone_full_refresh_runs_targets_in_parallel_and_preserves_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    let mut handles = Vec::new();
    let barrier = Arc::new(tokio::sync::Barrier::new(3));

    for idx in 0..3 {
        let barrier_c = barrier.clone();
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let b = barrier_c.clone();
                async move {
                    b.wait().await;
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        cfg.rclone_targets.push(RcloneTarget {
            id: format!("api-rc-{}", idx),
            name: format!("ApiRC-{}", idx),
            enabled: true,
            host: format!("http://{}", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        });
    }

    let state = build_test_api_state(tmp.path(), &cfg);
    let Json(body) = tokio::time::timeout(
        Duration::from_secs(5),
        action_rclone_full_refresh(State(state)),
    )
    .await
    .expect("action_rclone_full_refresh must run all 3 targets concurrently")
    .unwrap();

    for h in handles {
        h.abort();
    }

    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    for (idx, item) in results.iter().enumerate() {
        let s = item.as_str().unwrap();
        assert!(
            s.contains(&format!("Rclone [ApiRC-{}]", idx)),
            "expected ordered result at idx {}, got: {}",
            idx,
            s
        );
    }
}

#[tokio::test]
async fn test_http_mount_check_confines_sign_file_to_allowed_roots() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let rclone_dir = tmp.path().join("rclone");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_existing = outside_dir.join("secret.txt");
    let outside_missing = outside_dir.join("does_not_exist.txt");
    let inside_existing = allowed_dir.join(".mount_ok");
    let inside_missing = allowed_dir.join(".mount_missing");
    let rclone_existing = rclone_dir.join(".mount_ok");
    let rclone_missing = rclone_dir.join(".mount_missing");
    std::fs::write(&outside_existing, b"secret").unwrap();
    std::fs::write(&inside_existing, b"ok").unwrap();
    std::fs::write(&rclone_existing, b"ok").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    // Intentionally only configure allowed_dir in file_manager_roots, NOT rclone_dir
    cfg.file_manager_roots = vec![FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_dir.to_string_lossy().to_string(),
    }];

    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    state.coord.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    let app = build_router(state);

    let post_mount_check = |app: Router, sign_file: String| async move {
        let body = serde_json::to_vec(&CloudStatusRule {
            id: "m1".into(),
            name: "probe".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        })
        .unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/test/mount-check")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    };

    // Existing and missing files outside allowed roots uniformly return 403
    let (st_out_exist, _) =
        post_mount_check(app.clone(), outside_existing.to_string_lossy().to_string()).await;
    assert_eq!(st_out_exist, StatusCode::FORBIDDEN);

    let (st_out_miss, _) =
        post_mount_check(app.clone(), outside_missing.to_string_lossy().to_string()).await;
    assert_eq!(st_out_miss, StatusCode::FORBIDDEN);

    // Existing and missing paths inside --data-dir uniformly return 403
    let (st_data_db, _) = post_mount_check(
        app.clone(),
        data_dir.join("strmflow.db").to_string_lossy().to_string(),
    )
    .await;
    assert_eq!(st_data_db, StatusCode::FORBIDDEN);

    let (st_data_miss, _) = post_mount_check(
        app.clone(),
        data_dir.join("missing.db").to_string_lossy().to_string(),
    )
    .await;
    assert_eq!(st_data_miss, StatusCode::FORBIDDEN);

    // `..` traversal returns 403
    let (st_trav, _) = post_mount_check(
        app.clone(),
        format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
    )
    .await;
    assert_eq!(st_trav, StatusCode::FORBIDDEN);

    // Protected system path and escaping/dangling symlinks (with and without trailing `/`) return 403
    #[cfg(unix)]
    {
        let (st_sys, _) = post_mount_check(app.clone(), "/etc/passwd".to_string()).await;
        assert_eq!(st_sys, StatusCode::FORBIDDEN);

        let escape_existing = allowed_dir.join("escape_existing");
        let escape_data = allowed_dir.join("escape_data");
        let escape_missing = allowed_dir.join("escape_missing");
        std::os::unix::fs::symlink(&outside_existing, &escape_existing).unwrap();
        std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &escape_data).unwrap();
        std::os::unix::fs::symlink(&outside_missing, &escape_missing).unwrap();

        for bad_link in [
            escape_existing.to_string_lossy().to_string(),
            format!("{}/", escape_existing.to_string_lossy()),
            format!("{}/", escape_data.to_string_lossy()),
            escape_missing.to_string_lossy().to_string(),
            format!("{}/", escape_missing.to_string_lossy()),
        ] {
            let (st_esc, body) = post_mount_check(app.clone(), bad_link.clone()).await;
            assert_eq!(
                st_esc,
                StatusCode::FORBIDDEN,
                "expected 403 for '{}', got {} ({})",
                bad_link,
                st_esc,
                body
            );
        }
    }

    // Valid existing sign file inside allowed root or operator STRMFLOW_ALLOWED_LOCAL_ROOTS (even if not in file_manager_roots) returns 200
    for ok_path in [&inside_existing, &rclone_existing] {
        let (st_ok, body_ok) =
            post_mount_check(app.clone(), ok_path.to_string_lossy().to_string()).await;
        assert_eq!(st_ok, StatusCode::OK, "body: {}", body_ok);
        assert!(body_ok.contains("本地标志文件正常"));
    }

    // Valid missing sign file inside allowed root / operator allowlist preserves 400 dropped-mount behavior
    for missing_path in [&inside_missing, &rclone_missing] {
        let (st_dropped, body_dropped) =
            post_mount_check(app.clone(), missing_path.to_string_lossy().to_string()).await;
        assert_eq!(
            st_dropped,
            StatusCode::BAD_REQUEST,
            "body: {}",
            body_dropped
        );
        assert!(body_dropped.contains("不存在"));
    }
}

#[tokio::test]
async fn test_http_mount_check_unrestricted_self_hosted_policy() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let rclone_dir = tmp.path().join("rclone");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();

    let rclone_ok = rclone_dir.join(".mount_ok");
    let rclone_missing = rclone_dir.join(".mount_missing");
    std::fs::write(&rclone_ok, b"ok").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    // No file_manager_roots and no STRMFLOW_ALLOWED_LOCAL_ROOTS (default self-hosted Docker)
    let state = build_test_api_state(&data_dir, &cfg);
    let app = build_router(state);

    let post_mount_check = |app: Router, sign_file: String| async move {
        let body = serde_json::to_vec(&CloudStatusRule {
            id: "m1".into(),
            name: "probe".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        })
        .unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/test/mount-check")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        resp.status()
    };

    // Non-system, non-data-dir paths work out of the box when STRMFLOW_ALLOWED_LOCAL_ROOTS is unset
    assert_eq!(
        post_mount_check(app.clone(), rclone_ok.to_string_lossy().to_string()).await,
        StatusCode::OK
    );
    assert_eq!(
        post_mount_check(app.clone(), rclone_missing.to_string_lossy().to_string()).await,
        StatusCode::BAD_REQUEST
    );

    // --data-dir and protected system paths are still blocked with 403
    assert_eq!(
        post_mount_check(
            app.clone(),
            data_dir.join("strmflow.db").to_string_lossy().to_string()
        )
        .await,
        StatusCode::FORBIDDEN
    );
    #[cfg(unix)]
    {
        assert_eq!(
            post_mount_check(app.clone(), "/etc/passwd".to_string()).await,
            StatusCode::FORBIDDEN
        );
        let link_to_db = rclone_dir.join("db_link");
        std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &link_to_db).unwrap();
        assert_eq!(
            post_mount_check(app.clone(), format!("{}/", link_to_db.to_string_lossy())).await,
            StatusCode::FORBIDDEN
        );
    }
}

#[tokio::test]
async fn test_action_sync_all_incremental_rejects_during_shutdown_and_drains_in_flight() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx.clone();
    state.coord = state.coord.with_shutdown_rx(shutdown_rx);

    // Seed two drives with start_page_token so action_sync_all_incremental has work to spawn.
    for id in ["drv-sd-1", "drv-sd-2"] {
        state
            .coord
            .db
            .upsert_drive(&DriveRecord {
                drive_id: id.into(),
                account_id: String::new(),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 0,
                pull_stream_cap: 0,
                pull_calibrated_at: None,
                drive_name: format!("Drive {}", id),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: "tok-1".into(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 0,
                last_full_sync_at: None,
                last_inc_sync_at: None,
                provider_type: Default::default(),
                provider_config_json: "{}".to_string(),
            })
            .await
            .unwrap();
    }

    // Hold all sync_all_semaphore permits so the first call spawns a tracked in-flight task
    // waiting on a permit, then trigger shutdown and verify it drains cleanly without starting syncs.
    let held_permits = Arc::clone(&state.sync_all_semaphore)
        .acquire_many_owned(SYNC_ALL_INCREMENTAL_CONCURRENCY as u32)
        .await
        .unwrap();

    let app = build_router(state.clone());
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/sync-all-incremental")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Broadcast shutdown while the spawned task is waiting on permits.
    shutdown_tx.send(true).unwrap();

    // New requests after shutdown must be rejected with HTTP 503.
    let resp_503 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/sync-all-incremental")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_503.status(), StatusCode::SERVICE_UNAVAILABLE);

    // The in-flight tracked task should exit promptly via shutdown_rx even while permits are held.
    assert!(
        state
            .coord
            .drain_background_tasks(Duration::from_secs(2))
            .await,
        "in-flight action_sync_all_incremental task should drain cleanly on shutdown"
    );
    drop(held_permits);
    assert!(
        !state.coord.has_active_work(),
        "no incremental sync jobs should have been started after shutdown"
    );
}

#[tokio::test]
async fn test_action_rclone_full_refresh_returns_400_when_no_enabled_targets() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/rclone-full-refresh")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}
