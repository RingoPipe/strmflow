use super::super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_batched_meta_uploads_pooled_outside_strm_dir_locks_and_committed() {
    use axum::{
        extract::{Path as AxumPath, State},
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct UploadMockState {
        in_flight: Arc<AtomicUsize>,
        max_in_flight: Arc<AtomicUsize>,
        uploaded_ids: Arc<parking_lot::Mutex<Vec<String>>>,
        peak_in_flight_tx: tokio::sync::watch::Sender<usize>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (peak_in_flight_tx, mut peak_in_flight_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let mock_state = UploadMockState {
        in_flight: Arc::new(AtomicUsize::new(0)),
        max_in_flight: Arc::new(AtomicUsize::new(0)),
        uploaded_ids: Arc::new(parking_lot::Mutex::new(Vec::new())),
        peak_in_flight_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_batch_up.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_up");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Write 4 local .nfo files with current mtime (much newer than cloud modifiedTime 2020-01-01).
    for i in 0..4 {
        std::fs::write(
            strm_dir.join(format!("Ep{:02}.nfo", i)),
            format!("<local_edit>{}</local_edit>", i),
        )
        .unwrap();
    }

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_up", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                let changes: Vec<_> = (0..4)
                    .map(|i| {
                        json!({
                            "fileId": format!("meta_up_{}", i),
                            "removed": false,
                            "file": {
                                "id": format!("meta_up_{}", i),
                                "name": format!("Ep{:02}.nfo", i),
                                "mimeType": "text/xml",
                                "parents": ["dir_up"],
                                "size": "16",
                                "md5Checksum": format!("old_cloud_md5_{}", i),
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        })
                    })
                    .collect();
                Json(json!({
                    "newStartPageToken": "tok_up_2",
                    "changes": changes
                }))
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            patch(
                |State(st): State<UploadMockState>, AxumPath(id): AxumPath<String>| async move {
                    let cur = st.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    let peak = st.max_in_flight.fetch_max(cur, Ordering::SeqCst).max(cur);
                    let _ = st.peak_in_flight_tx.send(peak);
                    let mut release_rx = st.release_rx.clone();
                    let _ = release_rx.wait_for(|&released| released).await;
                    st.in_flight.fetch_sub(1, Ordering::SeqCst);
                    st.uploaded_ids.lock().push(id.clone());
                    let idx = id.trim_start_matches("meta_up_");
                    Json(json!({
                        "id": id,
                        "name": format!("Ep0{}.nfo", idx),
                        "parents": ["dir_up"],
                        "mimeType": "text/xml",
                        "size": "28",
                        "md5Checksum": format!("new_uploaded_md5_{}", idx),
                        "modifiedTime": "2026-01-02T00:00:00Z"
                    }))
                },
            ),
        )
        .with_state(mock_state.clone());

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc1 = make_test_sa_account_with_token_uri("acc_up_1", format!("{}/token", base_url));
    let acc2 = make_test_sa_account_with_token_uri("acc_up_2", format!("{}/token", base_url));
    db.upsert_account(&acc1).await.unwrap();
    db.upsert_account(&acc2).await.unwrap();

    let pool = AccountPool {
        id: "pool_up".into(),
        name: "UploadPool".into(),
        description: String::new(),
        account_ids: vec![acc1.id.clone(), acc2.id.clone()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_up".into(),
        account_id: acc1.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UpDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_up_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_up".into(),
            drive_id: "drv_inc_up".into(),
            parent_id: "drv_inc_up".into(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_inc_up", &strm_dir, &mount_dir);
    task.id = "task_inc_up".into();
    task.cloud_monitor_path = "/UpDrive/Shows".into();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.meta_upload_streams = 4;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_up", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(
        Duration::from_secs(5),
        peak_in_flight_rx.wait_for(|&peak| peak >= 2),
    )
    .await
    .expect("incremental sync must enter concurrent pooled metadata uploads")
    .unwrap();

    // `strm_dir_locks` must be free during batched incremental metadata uploads.
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released before batched incremental metadata uploads"
    );
    assert!(
        mock_state.max_in_flight.load(Ordering::SeqCst) >= 2,
        "expected pooled concurrent metadata uploads (max_in_flight >= 2), got {}",
        mock_state.max_in_flight.load(Ordering::SeqCst)
    );

    let _ = release_tx.send(true);
    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must complete after upload barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_uploaded, 4);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert_eq!(mock_state.uploaded_ids.lock().len(), 4);

    // Verify commit_incremental_batch_cas committed uploaded CloudNode MD5s and advanced cursor.
    let updated_drive = db.get_drive("drv_inc_up").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_up_2");
    let nodes = db.list_all_drive_nodes("drv_inc_up").await.unwrap();
    for i in 0..4 {
        let fid = format!("meta_up_{}", i);
        let node = nodes
            .iter()
            .find(|n| n.id == fid)
            .expect("uploaded metadata node must be committed to SQLite");
        assert_eq!(node.md5_checksum, format!("new_uploaded_md5_{}", i));
    }
}

#[tokio::test]
async fn test_incremental_sync_oversized_meta_queueing_and_bypass_modes() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::StatusCode,
        routing::get,
        Router,
    };

    let requested_files = Arc::new(Mutex::new(Vec::<String>::new()));
    let requested_srv = requested_files.clone();
    let app = Router::new()
        .route(
            "/drive/v3/files/:file_id",
            get(
                move |AxumState(reqs): AxumState<Arc<Mutex<Vec<String>>>>,
                      AxumPath(file_id): AxumPath<String>| async move {
                    reqs.lock().push(file_id.clone());
                    (StatusCode::OK, format!("<meta>{}</meta>", file_id))
                },
            ),
        )
        .with_state(requested_srv);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mnt");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let db = Database::open(&tmp.path().join("inc_oversized.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    let acc = make_test_sa_account("sa_inc_over", "proj_over", true);
    hub.seed_test_access_token(&acc.id, "tok_inc_over");
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_over".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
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

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_inc_over".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.meta_exts = ".nfo,.mka".into();
    task.max_meta_size_mb = 10;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let make_meta_change = |file_id: &str, name: &str, size: i64| ResolvedCloudChange {
        file_id: file_id.into(),
        is_dir: false,
        old_path: None,
        new_path: Some(format!("/MediaDrive/ShowA/{}", name)),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: file_id.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_show".into(),
            name: name.into(),
            mime_type: "application/octet-stream".into(),
            is_dir: false,
            size,
            md5_checksum: format!("md5_{}", file_id),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };

    // Approval enabled: normal metadata downloads while oversized metadata queues a pending batch.
    let initial_changes = vec![
        make_meta_change("f_small", "small.nfo", 128),
        make_meta_change("f_big_queue", "big_queue.mka", 20 * 1024 * 1024),
    ];
    let (stats_queued, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &initial_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(stats_queued.meta_downloaded, 1);
    assert_eq!(stats_queued.meta_oversize_skipped, 1);
    let batch_id = stats_queued
        .pending_approval_id
        .clone()
        .expect("oversized metadata should enqueue a pending approval batch");
    assert!(strm_dir.join("ShowA/small.nfo").exists());
    assert!(!strm_dir.join("ShowA/big_queue.mka").exists());

    let queued_batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("queued OversizedMeta batch must be persisted");
    assert_eq!(queued_batch.kind, ApprovalBatchKind::OversizedMeta);
    assert_eq!(queued_batch.oversized_meta_items.len(), 1);
    assert_eq!(queued_batch.oversized_meta_items[0].file_id, "f_big_queue");
    assert_eq!(queued_batch.oversized_meta_items[0].limit_mb, 10);
    assert!(!queued_batch.oversized_meta_items[0].use_local_mount);
    let _ = db.take_pending_approval(&batch_id).await.unwrap();

    // Approval disabled: oversized metadata is skipped without creating any pending approval batch.
    task.oversized_meta_approval_enabled = false;
    db.upsert_task(&task).await.unwrap();
    let disabled_changes = vec![make_meta_change(
        "f_big_disabled",
        "big_disabled.mka",
        25 * 1024 * 1024,
    )];
    let (stats_disabled, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &disabled_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(stats_disabled.meta_downloaded, 0);
    assert_eq!(stats_disabled.meta_oversize_skipped, 1);
    assert!(stats_disabled.pending_approval_id.is_none());
    assert!(!strm_dir.join("ShowA/big_disabled.mka").exists());
    assert!(db.list_pending_approvals().await.unwrap().is_empty());

    // max_meta_size_mb == 0 disables the size cap and downloads large metadata directly.
    task.max_meta_size_mb = 0;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();
    let unlimited_changes = vec![make_meta_change(
        "f_big_unlimited",
        "big_unlimited.mka",
        30 * 1024 * 1024,
    )];
    let (stats_unlimited, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &unlimited_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(stats_unlimited.meta_downloaded, 1);
    assert_eq!(stats_unlimited.meta_oversize_skipped, 0);
    assert!(stats_unlimited.pending_approval_id.is_none());
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("ShowA/big_unlimited.mka")).unwrap(),
        "<meta>f_big_unlimited</meta>"
    );
    assert!(db.list_pending_approvals().await.unwrap().is_empty());
    assert_eq!(
        *requested_files.lock(),
        vec!["f_small".to_string(), "f_big_unlimited".to_string()]
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
