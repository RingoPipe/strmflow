use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_waits_for_drive_lock() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let strm_file = strm_dir.join("Movie.strm");
    std::fs::write(&strm_file, "/mnt/media/Movie.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_approve_lock", "Drive", "dir_movies", "Movies").await;
    let task = SyncTask {
        id: "task_approve_1".into(),
        name: "ApproveTask".into(),
        enabled: true,
        drive_id: "drv_approve_lock".into(),
        cloud_monitor_path: "/Drive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_lock_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "circuit breaker test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Hold the drive lock simulating an active sync job.
    let drive_lock = coord.lock_for_drive("drv_approve_lock");
    let drive_guard = drive_lock.lock_owned().await;

    let c = coord.clone();
    let mut approve_handle =
        tokio::spawn(async move { c.approve_pending_batch("batch_lock_1").await });

    // Give the spawned approval task time to take the batch and block on lock_for_drive.
    let timed_out = tokio::time::timeout(Duration::from_millis(80), &mut approve_handle).await;
    assert!(
        timed_out.is_err(),
        "approve_pending_batch must wait while lock_for_drive is held"
    );
    assert!(
        strm_file.exists(),
        "local STRM file must not be deleted before drive lock is released"
    );

    // Release the drive lock and confirm approve_pending_batch completes and deletes the file.
    drop(drive_guard);
    let stats = tokio::time::timeout(Duration::from_secs(3), approve_handle)
        .await
        .expect("approve_pending_batch must complete after drive lock release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(
        !strm_file.exists(),
        "local STRM file must be deleted once drive lock is released"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_serializes_on_strm_dir_lock_while_keeping_drive_lock_free() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("ToDelete.strm");
    std::fs::write(&target, "/mount/ToDelete.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_appr_fs", "ApprFs", "dir_appr_fs_movies", "Movies").await;
    let task = SyncTask {
        id: "task_appr_fs".into(),
        name: "ApprFsTask".into(),
        enabled: true,
        drive_id: "drv_appr_fs".into(),
        cloud_monitor_path: "/ApprFs/Movies".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: tmp_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch_fs_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "test fs lock".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();

    let c = coord.clone();
    let mut handle = tokio::spawn(async move { c.approve_pending_batch("batch_fs_1").await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut handle)
            .await
            .is_err(),
        "approve_pending_batch must wait while strm_dir_locks is held"
    );
    assert!(
        target.exists(),
        "target file must not be deleted while strm_dir_locks is held"
    );
    assert!(
        coord.lock_for_drive("drv_appr_fs").try_lock().is_ok(),
        "drive_locks must remain free while approve_pending_batch waits on strm_dir_locks"
    );

    drop(fs_guard);
    let stats = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("approve_pending_batch must finish after strm_dir_locks release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_rejects_concurrent_duplicate_and_tracks_active_work() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("movie.strm");
    std::fs::write(&target, "/mnt/movie.mkv").unwrap();

    let db = Database::open(&tmp.path().join("approve_dup.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_appr_dup", "MediaDrive", "dir_dup_sub", "Movies").await;
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let task = make_test_meta_task("drv_appr_dup", &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch_dup_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "duplicate approval test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    // Park the first approval on drive_locks so the second concurrent call races while it is in flight.
    let drive_lock = coord.lock_for_drive("drv_appr_dup");
    let drive_guard = drive_lock.lock_owned().await;

    let c1 = coord.clone();
    let handle_1 = tokio::spawn(async move { c1.approve_pending_batch("batch_dup_1").await });

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "approval_execute" && j.can_cancel)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should be registered and cancellable");

    assert!(
        coord.has_active_work(),
        "active approval must be visible in SyncCoordinator::has_active_work"
    );

    let dup_err = coord
        .approve_pending_batch("batch_dup_1")
        .await
        .expect_err("second concurrent approve_pending_batch must fail with conflict error");
    assert!(
        dup_err.to_string().contains("正在执行中"),
        "unexpected conflict error: {}",
        dup_err
    );
    assert!(
        target.exists(),
        "target file must not be deleted while first approval is blocked"
    );

    drop(drive_guard);
    let stats = tokio::time::timeout(Duration::from_secs(3), handle_1)
        .await
        .expect("first approval should complete after drive_locks release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());
    assert!(db
        .get_pending_approval("batch_dup_1")
        .await
        .unwrap()
        .is_none());
    assert!(!coord.has_active_work());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_cancels_cleanly_on_strm_and_drive_locks() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("keep_on_cancel.strm");
    std::fs::write(&target, "/mnt/keep_on_cancel.mkv").unwrap();

    let db = Database::open(&tmp.path().join("approve_cancel.db")).unwrap();
    seed_indexed_approval_drive(
        &db,
        "drv_appr_cancel",
        "MediaDrive",
        "dir_cancel_sub",
        "Movies",
    )
    .await;
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let task = make_test_meta_task("drv_appr_cancel", &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch_cancel_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cancel approval test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    // Cancel while blocked on strm_dir_locks.
    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();
    let c1 = coord.clone();
    let h1 = tokio::spawn(async move { c1.approve_pending_batch("batch_cancel_1").await });
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(j) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "approval_execute")
            {
                return j.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should register while blocked on strm_dir_locks");

    coord.cancel_job(&job_id).unwrap();
    let res1 = tokio::time::timeout(Duration::from_secs(1), h1)
        .await
        .expect("cancelled approval waiting on strm_dir_locks must exit promptly")
        .unwrap();
    assert!(res1.is_err());
    assert!(target.exists(), "cancelled approval must delete zero files");
    assert!(
        db.get_pending_approval("batch_cancel_1")
            .await
            .unwrap()
            .is_some(),
        "pending approval row must remain intact after strm_dir_locks cancellation"
    );
    assert!(!coord.has_active_work());
    drop(fs_guard);

    // Cancel via shutdown_drain while blocked on drive_locks.
    let drive_lock = coord.lock_for_drive("drv_appr_cancel");
    let drive_guard = drive_lock.lock_owned().await;
    let c2 = coord.clone();
    let h2 = tokio::spawn(async move { c2.approve_pending_batch("batch_cancel_1").await });
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "approval_execute")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should register while blocked on drive_locks");

    assert!(
        coord.shutdown_drain(Duration::from_secs(2)).await,
        "shutdown_drain must cancel and drain approval waiting on drive_locks"
    );
    let res2 = tokio::time::timeout(Duration::from_secs(1), h2)
        .await
        .expect("approval cancelled by shutdown_drain must exit promptly")
        .unwrap();
    assert!(res2.is_err());
    assert!(
        target.exists(),
        "shutdown-cancelled approval must delete zero files"
    );
    assert!(
        db.get_pending_approval("batch_cancel_1")
            .await
            .unwrap()
            .is_some(),
        "pending approval row must remain intact after drive_locks cancellation"
    );
    drop(drive_guard);

    // Subsequent retry must succeed once locks are free, proving the RAII claim was released.
    let stats = coord.approve_pending_batch("batch_cancel_1").await.unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());
    assert!(db
        .get_pending_approval("batch_cancel_1")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_approve_pending_batch_confines_meta_paths_and_deserializes_legacy_batch() {
    let legacy_json = serde_json::json!({
        "id": "legacy-1",
        "task_id": "t1",
        "task_name": "Legacy",
        "created_at": Utc::now().to_rfc3339(),
        "reason": "legacy",
        "delete_strm_paths": ["/tmp/a.strm"],
        "delete_folder_paths": []
    });
    let legacy_batch: PendingApprovalBatch = serde_json::from_value(legacy_json)
        .expect("legacy batch without delete_meta_paths must deserialize");
    assert!(legacy_batch.delete_meta_paths.is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_meta_confine.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    let folder_dir = strm_dir.join("OldShow");
    std::fs::create_dir_all(&folder_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let strm_file = strm_dir.join("Movie.strm");
    let folder_strm = folder_dir.join("Ep01.strm");
    let confined_meta = strm_dir.join("Movie.nfo");
    let outside_meta = outside_dir.join("secret.nfo");
    std::fs::write(&strm_file, "/mnt/Movie.mkv").unwrap();
    std::fs::write(&folder_strm, "/mnt/OldShow/Ep01.mkv").unwrap();
    std::fs::write(&confined_meta, "<movie/>").unwrap();
    std::fs::write(&outside_meta, "<secret/>").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, tmp.path());
    task.id = "t_confine".into();
    task.name = "ConfineTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_meta_confine".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "approval meta confinement test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![folder_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![
            confined_meta.to_string_lossy().to_string(),
            outside_meta.to_string_lossy().to_string(),
        ],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert_eq!(stats.meta_deleted_or_gc, 1);
    assert!(!strm_file.exists());
    assert!(!folder_dir.exists());
    assert!(!confined_meta.exists());
    assert!(
        outside_meta.exists(),
        "out-of-root metadata path must never be deleted by approve_pending_batch"
    );

    coord.shutdown_log_writer().await;
}
