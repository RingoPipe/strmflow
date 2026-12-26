use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_unblocks_overlapping_approve_pending_batch_during_http_transfer() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct BarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let state = BarrierState {
        dl_entered_tx,
        dl_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_approve_unblock.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_overlap");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let stale_strm = strm_dir.join("StaleApproved.strm");
    std::fs::write(&stale_strm, "/mount/StaleApproved.mkv").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_unblock", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_unblock_nfo",
            get(|State(st): State<BarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<unblocked_nfo/>"
            }),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_unblock", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_unblock".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UnblockDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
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
                id: "dir_movies".into(),
                drive_id: "drv_unblock".into(),
                parent_id: "drv_unblock".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_unblock_nfo".into(),
                drive_id: "drv_unblock".into(),
                parent_id: "dir_movies".into(),
                name: "MovieA.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_unblock".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_unblock", &strm_dir, &mount_dir);
    task.id = "task_unblock".into();
    task.cloud_monitor_path = "/UnblockDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_overlap_unblock".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "overlapping approval during full sync".into(),
        breaker_meta: None,
        delete_strm_paths: vec![stale_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_unblock", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach mock HTTP metadata download")
        .unwrap();

    // Overlapping approval must finish while the mock HTTP download remains blocked.
    let approval_stats = tokio::time::timeout(
        Duration::from_secs(2),
        coord.approve_pending_batch("batch_overlap_unblock"),
    )
    .await
    .expect("approve_pending_batch must not block on full sync HTTP metadata download")
    .unwrap();
    assert_eq!(approval_stats.strm_deleted, 1);
    assert!(
        !stale_strm.exists(),
        "approved stale STRM must be deleted while full sync HTTP transfer is paused"
    );

    // Holding strm_dir_locks must block staged commit until released.
    let commit_blocker = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();
    let _ = dl_release_tx.send(true);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !strm_dir.join("MovieA.nfo").exists(),
        "staged metadata commit must wait for strm_dir_locks before writing target file"
    );
    drop(commit_blocker);

    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must finish after releasing commit lock")
        .unwrap()
        .unwrap();
    assert_eq!(stats.meta_downloaded, 1);
    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("MovieA.nfo")).unwrap(),
        "<unblocked_nfo/>"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_concurrent_folder_delete_during_download_does_not_recreate_folder() {
    use axum::{
        body::Bytes,
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct ConcurrentDeleteState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
        uploaded_payload: Arc<Mutex<Vec<u8>>>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let uploaded_payload = Arc::new(Mutex::new(Vec::new()));
    let state = ConcurrentDeleteState {
        dl_entered_tx,
        dl_release_rx,
        uploaded_payload: Arc::clone(&uploaded_payload),
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_concurrent_del.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_del_safe");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Local metadata file newer than cloud triggers an overwrite upload snapshotted under fs_guard.
    let keep_nfo = strm_dir.join("Keep.nfo");
    std::fs::write(&keep_nfo, "<snapshot_v1/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_delsafe", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_show_nfo",
            get(|State(st): State<ConcurrentDeleteState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<orphan_if_recreated/>"
            }),
        )
        .route(
            "/upload/drive/v3/files/file_keep_nfo",
            patch(
                |State(st): State<ConcurrentDeleteState>, body: Bytes| async move {
                    *st.uploaded_payload.lock() = body.to_vec();
                    Json(json!({
                        "id": "file_keep_nfo",
                        "name": "Keep.nfo",
                        "parents": ["dir_movies"],
                        "mimeType": "text/xml",
                        "size": "14",
                        "md5Checksum": "md5_keep_uploaded",
                        "modifiedTime": "2026-01-03T00:00:00Z"
                    }))
                },
            ),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_delsafe", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_delsafe".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DelSafeDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 5,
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
                id: "dir_movies".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "drv_delsafe".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir_show_a".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_movies".into(),
                name: "ShowA".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_show_mkv".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_show_a".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_mkv".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_show_nfo".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_show_a".into(),
                name: "Ep01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 22,
                md5_checksum: "md5_show_nfo".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_keep_nfo".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_movies".into(),
                name: "Keep.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: "old_cloud_md5".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_delsafe", &strm_dir, &mount_dir);
    task.id = "task_delsafe".into();
    task.cloud_monitor_path = "/DelSafeDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.num_threads = 1;
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_delsafe", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach unlocked metadata download")
        .unwrap();

    let show_dir = strm_dir.join("ShowA");
    assert!(
        show_dir.is_dir(),
        "initial reconciliation must have created ShowA before releasing strm_dir_locks"
    );
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be free during metadata HTTP download"
    );

    // Simulate a concurrent job deleting ShowA and mutating Keep.nfo while unlocked.
    std::fs::remove_dir_all(&show_dir).unwrap();
    std::fs::write(&keep_nfo, "<mutated_after_snapshot/>").unwrap();

    let _ = dl_release_tx.send(true);
    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must complete after download barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(stats.meta_downloaded, 0);
    assert_eq!(stats.meta_uploaded, 1);
    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert!(
        !show_dir.exists(),
        "deleted target folder must not be recreated by staged metadata commit"
    );
    assert!(
        !show_dir.join("Ep01.nfo").exists(),
        "orphan metadata file must not be written into deleted folder"
    );
    let uploaded_text = String::from_utf8_lossy(&uploaded_payload.lock()).to_string();
    assert!(
        uploaded_text.contains("<snapshot_v1/>"),
        "metadata upload must use bytes snapshotted while strm_dir_locks was held, got: {}",
        uploaded_text
    );
    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(crate::engine::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up when staged files are skipped"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
