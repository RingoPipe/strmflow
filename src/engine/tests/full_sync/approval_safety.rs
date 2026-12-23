use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::time::Duration;

#[tokio::test]
async fn test_approve_pending_batch_emby_delete_bypasses_live_snapshot_but_keeps_confinement() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_emby.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let drive = make_test_drive_record("drv_emby_appr", "MediaDrive", "tok_emby");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "fld_emby_movies".into(),
                drive_id: "drv_emby_appr".into(),
                parent_id: "drv_emby_appr".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_still_on_cloud".into(),
                drive_id: "drv_emby_appr".into(),
                parent_id: "fld_emby_movies".into(),
                name: "StillOnCloud.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 5_000_000,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token("drv_emby_appr", "tok_emby")
        .await
        .unwrap();

    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let confined_strm = strm_dir.join("StillOnCloud.strm");
    let outside_strm = outside_dir.join("Outside.strm");
    std::fs::write(&confined_strm, "/mnt/StillOnCloud.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/Outside.mkv").unwrap();

    let mut task = make_test_meta_task("drv_emby_appr", &strm_dir, tmp.path());
    task.id = "task_emby_appr".into();
    task.name = "EmbyApprTask".into();
    task.cloud_monitor_path = "/MediaDrive/Movies".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_emby_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: format!(
            "{}超过单次删除上限",
            crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX
        ),
        breaker_meta: None,
        delete_strm_paths: vec![
            confined_strm.to_string_lossy().to_string(),
            outside_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(
        stats.strm_deleted, 1,
        "Emby delete approval must delete confined STRM even when source media still exists on cloud"
    );
    assert!(!confined_strm.exists());
    assert!(
        outside_strm.exists(),
        "Emby delete approval must still enforce STRM root confinement"
    );
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_on_cloud_and_local_snapshot_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_snapshot_gaps.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target_strm = strm_dir.join("KeepMe.strm");
    std::fs::write(&target_strm, "/mnt/KeepMe.mkv").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Unindexed cloud drive (total_nodes == 0) must fail closed.
    let empty_drive = make_test_drive_record("drv_empty_tree", "EmptyDrive", "tok_empty");
    db.upsert_drive(&empty_drive).await.unwrap();
    let mut cloud_task = make_test_meta_task("drv_empty_tree", &strm_dir, tmp.path());
    cloud_task.id = "task_empty_tree".into();
    cloud_task.cloud_monitor_path = "/EmptyDrive/Movies".into();
    db.upsert_task(&cloud_task).await.unwrap();
    let batch_empty_tree = PendingApprovalBatch {
        id: "batch_empty_tree".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: cloud_task.id.clone(),
        task_name: cloud_task.name.clone(),
        created_at: Utc::now(),
        reason: "unindexed drive".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_empty_tree).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_empty_tree.id)
        .await
        .is_err());
    assert!(target_strm.exists());
    assert!(db
        .get_pending_approval(&batch_empty_tree.id)
        .await
        .unwrap()
        .is_some());

    // Indexed drive with missing mapping folder path must fail closed.
    seed_indexed_approval_drive(&db, "drv_missing_root", "HasTree", "fld_other", "Other").await;
    let mut missing_root_task = make_test_meta_task("drv_missing_root", &strm_dir, tmp.path());
    missing_root_task.id = "task_missing_root".into();
    missing_root_task.cloud_monitor_path = "/HasTree/NonExistent".into();
    db.upsert_task(&missing_root_task).await.unwrap();
    let batch_missing_root = PendingApprovalBatch {
        id: "batch_missing_root".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: missing_root_task.id.clone(),
        task_name: missing_root_task.name.clone(),
        created_at: Utc::now(),
        reason: "missing root".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_missing_root).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_missing_root.id)
        .await
        .is_err());
    assert!(target_strm.exists());

    // Local mode with empty local_mount_root must fail closed.
    let mut empty_mount_task = make_test_meta_task("", &strm_dir, Path::new(""));
    empty_mount_task.id = "task_empty_mount".into();
    empty_mount_task.local_mount_root = String::new();
    db.upsert_task(&empty_mount_task).await.unwrap();
    let batch_empty_mount = PendingApprovalBatch {
        id: "batch_empty_mount".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: empty_mount_task.id.clone(),
        task_name: empty_mount_task.name.clone(),
        created_at: Utc::now(),
        reason: "empty local mount".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_empty_mount).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_empty_mount.id)
        .await
        .is_err());
    assert!(target_strm.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_fails_closed_when_task_roots_change_during_lock_wait() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_toctou.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let strm_dir_a = tmp.path().join("strm_a");
    let strm_dir_b = tmp.path().join("strm_b");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir_a).unwrap();
    std::fs::create_dir_all(&strm_dir_b).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let target = strm_dir_a.join("Toctou.strm");
    std::fs::write(&target, "/mnt/Toctou.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir_a, &mount_dir);
    task.id = "task_toctou".into();
    task.name = "ToctouTask".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_toctou".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "toctou test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir_a, None)
        .await
        .unwrap();
    let c = coord.clone();
    let handle = tokio::spawn(async move { c.approve_pending_batch("batch_toctou").await });
    tokio::time::sleep(Duration::from_millis(60)).await;

    // Edit task's strm_output_dir while approval is waiting on strm_dir_locks.
    task.strm_output_dir = strm_dir_b.to_string_lossy().to_string();
    db.upsert_task(&task).await.unwrap();
    drop(fs_guard);

    let res = tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("approval should finish promptly after lock release")
        .unwrap();
    assert!(
        res.is_err(),
        "approval must fail closed when task STRM roots change while waiting on lock"
    );
    assert!(
        target.exists(),
        "target file must not be deleted on TOCTOU mismatch"
    );
    assert!(db
        .get_pending_approval("batch_toctou")
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_blocks_strm_root_alias_folder_delete_and_obstructed_meta() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_root_alias.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("Show");
    let safe_strm = strm_dir.join("Safe.strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(&safe_strm, "/mnt/Safe.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_root_alias".into();
    task.name = "RootAliasTask".into();
    task.direct_folder_delete_fastpath = true;
    db.upsert_task(&task).await.unwrap();

    let root_alias = show_dir.join("..");
    let batch_alias = PendingApprovalBatch {
        id: "batch_root_alias".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "root alias guard test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![root_alias.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_alias).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch_alias.id).await.unwrap();
    assert_eq!(stats.folders_fast_deleted, 0);
    assert!(
        strm_dir.exists() && safe_strm.exists(),
        "non-canonical alias of strm_root must never delete strm_root or its contents"
    );

    // Obstructed metadata delete (directory at a confined .nfo path) must fail and retain row.
    let obstructed_meta = strm_dir.join("Blocked.nfo");
    std::fs::create_dir_all(&obstructed_meta).unwrap();
    let batch_obstructed = PendingApprovalBatch {
        id: "batch_obstructed_meta".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "obstructed meta test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![obstructed_meta.to_string_lossy().to_string()],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_obstructed).await.unwrap();
    assert!(
        coord
            .approve_pending_batch(&batch_obstructed.id)
            .await
            .is_err(),
        "obstructed metadata delete must return Err"
    );
    assert!(db
        .get_pending_approval(&batch_obstructed.id)
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reject_pending_batch_preserves_batch_when_ignored_meta_write_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db_path = tmp.path().join("reject_fail.db");
    let db = Database::open(&db_path).unwrap();
    let mut task = make_test_meta_task("drv_reject_fail", &strm_dir, &mount_dir);
    task.id = "task_reject_fail".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_reject_fail".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.mka".into(),
            drive_id: task.drive_id.clone(),
            file_id: "f1".into(),
            rel_path: "big.mka".into(),
            full_cloud_path: "/big.mka".into(),
            dst_path: strm_dir.join("big.mka").to_string_lossy().to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 200 * 1024 * 1024,
            limit_mb: 100,
        }],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute_batch("DROP TABLE ignored_oversized_meta;")
            .unwrap();
    }

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let err = coord
        .reject_pending_batch(&batch.id, true)
        .await
        .expect_err("reject_pending_batch must fail when ignored_oversized_meta write fails");
    assert!(!err.to_string().is_empty());
    assert!(
        db.get_pending_approval(&batch.id).await.unwrap().is_some(),
        "pending batch must remain intact when record_ignored_oversized_meta fails"
    );
    assert!(
        db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled,
        "task reminder setting must remain enabled when ignored meta write fails"
    );
    coord.shutdown_log_writer().await;
}
