use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::time::Instant;

#[tokio::test]
async fn test_commit_tree_pull_window_defers_empty_change_token_and_gates_on_retryable_errors() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp_dir = std::env::temp_dir().join(format!(
        "sf_tp_empty_defer_err_gate_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_tp_gate".into(),
        name: "AccTpGate".into(),
        email: "tpgate@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_tp_gate";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let nodes = vec![
        CloudNode {
            id: "show_1".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "Show1".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "meta_1".into(),
            drive_id: drive_id.into(),
            parent_id: "show_1".into(),
            name: "poster.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 16,
            md5_checksum: "md5_p1".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_tp_gate".into();
    task.name = "TaskTpGate".into();
    task.download_missing_meta = true;
    db.upsert_task(&task).await.unwrap();

    let fail_dl = Arc::new(AtomicBool::new(true));
    let fail_dl_srv = fail_dl.clone();
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_tp_gate",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/files/:id",
            get(move || {
                let fail = fail_dl_srv.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "simulated dl fail".to_string(),
                        )
                    } else {
                        (axum::http::StatusCode::OK, "<nfo>ok</nfo>".to_string())
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    gdrive.set_test_drive_api_base(base_url);
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Empty-change window token bump with `defer_window_token = true` must defer commit.
    let outcome = {
        let lock = coord.lock_for_drive(drive_id);
        let _guard = lock.lock().await;
        coord
            .commit_tree_pull_window_locked(
                drive.clone(),
                Instant::now(),
                "tok_100".into(),
                true,
                Ok(("tok_200".into(), Vec::new())),
            )
            .await
            .unwrap()
    };
    assert_eq!(outcome.pending_window_token.as_deref(), Some("tok_200"));
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100",
        "empty-change window token must stay deferred until reconciliation succeeds"
    );

    let cfg = db.load_config().unwrap();
    let (ok_fail, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            outcome.pending_window_token.as_deref(),
            vec![task.clone()],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    assert!(!ok_fail);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100",
        "retryable task errors during TreeRebuildReconcile must block pending_window_token commit"
    );

    fail_dl.store(false, Ordering::SeqCst);
    let (ok_pass, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            outcome.pending_window_token.as_deref(),
            vec![task],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    srv.abort();

    assert!(ok_pass);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200",
        "pending_window_token must commit once reconciliation finishes with zero retryable errors"
    );
    assert!(strm_dir.join("Show1").join("poster.nfo").exists());

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_tree_rebuild_reconcile_permanent_error_commits_and_retryable_hits_deferral_cap() {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_tp_perm_and_cap_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_tp_cap".into(),
        name: "AccTpCap".into(),
        email: "tpcap@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_tp_cap";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "TpCapDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "show_1".into(),
                drive_id: drive_id.into(),
                parent_id: drive_id.into(),
                name: "Show1".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "nfo_1".into(),
                drive_id: drive_id.into(),
                parent_id: "show_1".into(),
                name: "poster.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_nfo".into(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_tp_cap".into();
    task.name = "TaskTpCap".into();
    task.cloud_monitor_path = "/TpCapDrive".into();
    task.download_missing_meta = true;
    db.upsert_task(&task).await.unwrap();

    // mode 0 = HTTP 403 fileNotDownloadable (permanent), mode 1 = HTTP 500 (retryable).
    let mode = Arc::new(AtomicU8::new(0));
    let mode_srv = mode.clone();
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_tp_cap",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(move || {
                let m = mode_srv.clone();
                async move {
                    if m.load(Ordering::SeqCst) == 0 {
                        (
                            StatusCode::FORBIDDEN,
                            r#"{"error":{"code":403,"message":"fileNotDownloadable"}}"#,
                        )
                    } else {
                        (StatusCode::INTERNAL_SERVER_ERROR, "simulated 500")
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());
    let cfg = db.load_config().unwrap();

    // Permanent HTTP 403 fileNotDownloadable must NOT block pending_window_token commit.
    let (ok_perm, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            Some("tok_200"),
            vec![task.clone()],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    assert!(ok_perm);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200",
        "permanent HTTP 403 error during TreeRebuildReconcile must not stall pending_window_token"
    );

    // Retryable HTTP 500 defers up to MAX_CONSECUTIVE_TOKEN_DEFERRALS, then force-commits.
    mode.store(1, Ordering::SeqCst);
    for attempt in 1..=crate::engine::MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let (ok, _) = coord
            .reconcile_tree_rebuild_window_with_control(
                drive_id,
                &drive.drive_name,
                "tok_200",
                Vec::new(),
                Some("tok_300"),
                vec![task.clone()],
                &cfg,
                true,
                None,
            )
            .await
            .unwrap();
        assert!(!ok);
        assert_eq!(
            db.get_drive(drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_200",
            "attempt {} should still defer pending_window_token",
            attempt
        );
    }

    let (ok_cap, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_200",
            Vec::new(),
            Some("tok_300"),
            vec![task],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    srv.abort();

    assert!(!ok_cap);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_300",
        "reaching deferral cap during TreeRebuildReconcile must force-commit pending_window_token"
    );
    let has_cap_error = coord
        .log_ring
        .lock()
        .iter()
        .any(|ev| ev.level == "ERROR" && ev.message.contains("达到暂缓上限"));
    assert!(
        has_cap_error,
        "TreeRebuildReconcile force-commit at deferral cap must emit an ERROR log"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
