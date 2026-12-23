use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_spawn_approve_oversized_meta_background_and_graceful_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(mount_dir.join("big1.mka"), b"audio-track-1").unwrap();
    std::fs::write(mount_dir.join("big2.mka"), b"audio-track-2").unwrap();

    let db = Database::open(&tmp.path().join("bg_approval.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx)
    .with_shutdown_tx(shutdown_tx.clone());

    let mut task = make_test_meta_task("drv_bg_appr", &strm_dir, &mount_dir);
    task.id = "task_bg_appr".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let make_batch = |id: &str| PendingApprovalBatch {
        id: id.into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized meta batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            PendingOversizedMetaItem {
                item_key: "big1.mka".into(),
                drive_id: task.drive_id.clone(),
                file_id: "f1".into(),
                rel_path: "big1.mka".into(),
                full_cloud_path: "/big1.mka".into(),
                dst_path: strm_dir.join("big1.mka").to_string_lossy().to_string(),
                local_mount_root: mount_dir.to_string_lossy().to_string(),
                use_local_mount: true,
                file_size: 200 * 1024 * 1024,
                limit_mb: 100,
            },
            PendingOversizedMetaItem {
                item_key: "big2.mka".into(),
                drive_id: task.drive_id.clone(),
                file_id: "f2".into(),
                rel_path: "big2.mka".into(),
                full_cloud_path: "/big2.mka".into(),
                dst_path: strm_dir.join("big2.mka").to_string_lossy().to_string(),
                local_mount_root: mount_dir.to_string_lossy().to_string(),
                use_local_mount: true,
                file_size: 300 * 1024 * 1024,
                limit_mb: 100,
            },
        ],
        media_migration_items: Vec::new(),
    };

    // Hold strm_dir_locks so the background job parks right before moving staged files,
    // allowing us to verify duplicate-claim rejection and active job registration.
    let fs_guard = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_dir), None)
        .await
        .unwrap();
    let batch1 = make_batch("batch_bg_ok");
    db.save_pending_approval(&batch1).await.unwrap();

    let start_resp = coord
        .spawn_approve_pending_batch_with_selection(&batch1.id, Some(vec!["big1.mka".into()]))
        .await
        .expect("background approval should start immediately");
    assert!(start_resp.started);
    assert!(!start_resp.job_id.is_empty());

    let dup_err = coord
        .spawn_approve_pending_batch_with_selection(&batch1.id, Some(vec!["big1.mka".into()]))
        .await
        .expect_err("duplicate concurrent background approval must fail");
    assert!(dup_err
        .downcast_ref::<super::super::ApprovalBatchInFlightError>()
        .is_some());

    drop(fs_guard);
    assert!(coord.drain_background_tasks(Duration::from_secs(5)).await);

    assert_eq!(
        std::fs::read_to_string(strm_dir.join("big1.mka")).unwrap(),
        "audio-track-1"
    );
    assert!(!strm_dir.join("big2.mka").exists());
    assert!(db.get_pending_approval(&batch1.id).await.unwrap().is_none());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("big2.mka"),
        Some(&(300 * 1024 * 1024))
    );

    // Park a second background approval on strm_dir_locks and verify graceful shutdown
    // cancels and drains it cleanly without leaking .strmflow_stage_* directories.
    let fs_guard_2 = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_dir), None)
        .await
        .unwrap();
    let batch2 = make_batch("batch_bg_shutdown");
    db.save_pending_approval(&batch2).await.unwrap();

    let start_resp_2 = coord
        .spawn_approve_pending_batch_with_selection(&batch2.id, Some(vec!["big2.mka".into()]))
        .await
        .expect("second background approval should start");
    assert!(start_resp_2.started);

    let _ = shutdown_tx.send(true);
    assert!(
        coord.shutdown_drain(Duration::from_secs(3)).await,
        "shutdown_drain must cancel and drain active approval job"
    );
    assert!(
        coord.drain_background_tasks(Duration::from_secs(3)).await,
        "drain_background_tasks must complete cleanly"
    );
    drop(fs_guard_2);

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let leaked = std::fs::read_dir(&strm_dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(crate::engine::full_sync::META_STAGE_DIR_PREFIX)
                });
            if !leaked {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("zero .strmflow_stage_* directories should remain after shutdown");

    assert!(
        db.get_pending_approval(&batch2.id).await.unwrap().is_some(),
        "cancelled approval batch must remain pending in database"
    );
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_oversized_meta_empty_selected_keys_rejected_and_partial_failure_pruned() {
    let tmp = tempfile::tempdir().unwrap();
    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(mount_dir.join("ok.mka"), b"ok-payload").unwrap();
    std::fs::write(mount_dir.join("ignored.mka"), b"ignored-payload").unwrap();

    let db = Database::open(&tmp.path().join("partial_approve.db")).unwrap();
    let mut task = make_test_meta_task("drv_partial_meta", &strm_dir, &mount_dir);
    task.id = "task_partial_meta".into();
    task.meta_download_source = MetaDownloadSource::LocalMount;
    db.upsert_task(&task).await.unwrap();

    let make_item = |name: &str, size: i64| PendingOversizedMetaItem {
        item_key: name.into(),
        drive_id: task.drive_id.clone(),
        file_id: String::new(),
        rel_path: name.into(),
        full_cloud_path: name.into(),
        dst_path: strm_dir.join(name).to_string_lossy().to_string(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        use_local_mount: true,
        file_size: size,
        limit_mb: 100,
    };

    let batch = PendingApprovalBatch {
        id: "batch_partial_meta".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_item("ok.mka", 150 * 1024 * 1024),
            make_item("missing.mka", 180 * 1024 * 1024),
            make_item("ignored.mka", 220 * 1024 * 1024),
        ],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    assert!(coord
        .approve_pending_batch_with_selection(&batch.id, Some(vec![]))
        .await
        .is_err());
    assert!(coord
        .spawn_approve_pending_batch_with_selection(&batch.id, Some(vec![]))
        .await
        .is_err());
    assert!(!strm_dir.join("ok.mka").exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_some());

    let stats = coord
        .approve_pending_batch_with_selection(
            &batch.id,
            Some(vec!["ok.mka".into(), "missing.mka".into()]),
        )
        .await
        .unwrap();
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(!stats.errors.is_empty());
    assert_eq!(stats.sample_actions, vec!["[放行超大元数据] ok.mka"]);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("ok.mka")).unwrap(),
        "ok-payload"
    );
    assert!(!strm_dir.join("ignored.mka").exists());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("ignored.mka"),
        Some(&(220 * 1024 * 1024))
    );

    let remaining = db
        .get_pending_approval(&batch.id)
        .await
        .unwrap()
        .expect("failed item must remain in pending batch");
    assert_eq!(remaining.oversized_meta_items.len(), 1);
    assert_eq!(remaining.oversized_meta_items[0].item_key, "missing.mka");

    std::fs::write(mount_dir.join("missing.mka"), b"recovered-payload").unwrap();
    let retry_stats = coord
        .approve_pending_batch_with_selection(&batch.id, None)
        .await
        .unwrap();
    assert_eq!(retry_stats.meta_downloaded, 1);
    assert!(retry_stats.errors.is_empty());
    assert_eq!(
        retry_stats.sample_actions,
        vec!["[放行超大元数据] missing.mka"]
    );
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_oversized_meta_cloud_drive_api_and_token_exchange() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::{HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };

    #[derive(Clone, Default)]
    struct CloudMockState {
        token_hits: Arc<AtomicUsize>,
        requested_files: Arc<Mutex<Vec<String>>>,
    }

    async fn handle_token(AxumState(st): AxumState<CloudMockState>) -> Json<serde_json::Value> {
        st.token_hits.fetch_add(1, Ordering::SeqCst);
        Json(serde_json::json!({ "access_token": "cloud-appr-tok", "expires_in": 3600 }))
    }

    async fn handle_download(
        AxumState(st): AxumState<CloudMockState>,
        AxumPath(file_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> (StatusCode, String) {
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth != "Bearer cloud-appr-tok" {
            return (StatusCode::UNAUTHORIZED, "missing token".into());
        }
        st.requested_files.lock().push(file_id.clone());
        (StatusCode::OK, format!("cloud-payload:{}", file_id))
    }

    let state = CloudMockState::default();
    let app = Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:file_id", get(handle_download))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let db = Database::open(&tmp.path().join("cloud_appr.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_cloud_appr", String::new());
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_test_drive_record("drv_cloud_appr", "CloudDrive", "1");
    drive.account_id = acc.id.clone();
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_cloud_appr".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let make_cloud_item = |key: &str, file_id: &str, size: i64| PendingOversizedMetaItem {
        item_key: key.into(),
        drive_id: drive.drive_id.clone(),
        file_id: file_id.into(),
        rel_path: key.into(),
        full_cloud_path: format!("/CloudDrive/{}", key),
        dst_path: strm_dir.join(key).to_string_lossy().to_string(),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size: size,
        limit_mb: 100,
    };
    let batch = PendingApprovalBatch {
        id: "batch_cloud_ok".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cloud oversized meta".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_cloud_item("selected.mka", "f_cloud_sel", 180 * 1024 * 1024),
            make_cloud_item("unselected.mka", "f_cloud_ign", 240 * 1024 * 1024),
        ],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let stats = coord
        .approve_pending_batch_with_selection(&batch.id, Some(vec!["selected.mka".into()]))
        .await
        .expect("cloud DriveApi oversized approval should succeed");
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        *state.requested_files.lock(),
        vec!["f_cloud_sel".to_string()]
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("selected.mka")).unwrap(),
        "cloud-payload:f_cloud_sel"
    );
    assert!(!strm_dir.join("unselected.mka").exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("unselected.mka"),
        Some(&(240 * 1024 * 1024))
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_oversized_meta_confinement_rejection_and_partial_failure_retention() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    #[derive(Clone, Default)]
    struct PartialCloudState {
        requested_files: Arc<Mutex<Vec<String>>>,
    }

    async fn handle_token() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "access_token": "cloud-partial-tok", "expires_in": 3600 }))
    }

    async fn handle_download(
        AxumState(st): AxumState<PartialCloudState>,
        AxumPath(file_id): AxumPath<String>,
    ) -> (StatusCode, String) {
        st.requested_files.lock().push(file_id.clone());
        if file_id == "f_cloud_fail" {
            // HTTP 400 fails deterministically without poisoning the account pool.
            return (StatusCode::BAD_REQUEST, "bad cloud file".into());
        }
        (StatusCode::OK, format!("ok-bytes:{}", file_id))
    }

    let state = PartialCloudState::default();
    let app = Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:file_id", get(handle_download))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let db = Database::open(&tmp.path().join("cloud_partial_confine.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_cloud_part", String::new());
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_test_drive_record("drv_cloud_part", "CloudDrive", "1");
    drive.account_id = acc.id.clone();
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_cloud_part".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let outside_dst = outside_dir.join("escape.mka");
    let make_item = |key: &str, file_id: &str, dst: PathBuf, size: i64| PendingOversizedMetaItem {
        item_key: key.into(),
        drive_id: drive.drive_id.clone(),
        file_id: file_id.into(),
        rel_path: key.into(),
        full_cloud_path: format!("/CloudDrive/{}", key),
        dst_path: dst.to_string_lossy().to_string(),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size: size,
        limit_mb: 100,
    };
    let batch = PendingApprovalBatch {
        id: "batch_cloud_partial".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cloud partial batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_item(
                "good.mka",
                "f_cloud_good",
                strm_dir.join("good.mka"),
                150 * 1024 * 1024,
            ),
            make_item(
                "escape.mka",
                "f_cloud_escape",
                outside_dst.clone(),
                170 * 1024 * 1024,
            ),
            make_item(
                "fail.mka",
                "f_cloud_fail",
                strm_dir.join("fail.mka"),
                190 * 1024 * 1024,
            ),
            make_item(
                "muted.mka",
                "f_cloud_muted",
                strm_dir.join("muted.mka"),
                210 * 1024 * 1024,
            ),
        ],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let stats = coord
        .approve_pending_batch_with_selection(
            &batch.id,
            Some(vec![
                "good.mka".into(),
                "escape.mka".into(),
                "fail.mka".into(),
            ]),
        )
        .await
        .unwrap();

    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(
        stats
            .errors
            .iter()
            .any(|e| e.contains("escape.mka") && e.contains("超出任务输出目录")),
        "out-of-root dst_path must record confinement rejection error: {:?}",
        stats.errors
    );
    assert!(
        stats.errors.len() >= 2,
        "both confinement rejection and HTTP 400 failure must appear in stats.errors: {:?}",
        stats.errors
    );
    assert!(
        !outside_dst.exists(),
        "out-of-root file must never be written"
    );
    let requested = state.requested_files.lock().clone();
    assert!(
        !requested.iter().any(|id| id == "f_cloud_escape"),
        "out-of-root item must skip DriveApi download entirely"
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("good.mka")).unwrap(),
        "ok-bytes:f_cloud_good"
    );
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("muted.mka"),
        Some(&(210 * 1024 * 1024))
    );

    let retained = db
        .get_pending_approval(&batch.id)
        .await
        .unwrap()
        .expect("partial failure must retain failed items in pending_approvals");
    let retained_keys: Vec<&str> = retained
        .oversized_meta_items
        .iter()
        .map(|i| i.item_key.as_str())
        .collect();
    assert_eq!(retained_keys, vec!["escape.mka", "fail.mka"]);

    srv.abort();
    coord.shutdown_log_writer().await;
}
