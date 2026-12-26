use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_when_task_missing_or_roots_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_fail_closed.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    let strm_file = strm_dir.join("Movie.strm");
    let folder_strm = show_dir.join("Ep01.strm");
    std::fs::write(&strm_file, "/mnt/Movie.mkv").unwrap();
    std::fs::write(&folder_strm, "/mnt/ShowA/Ep01.mkv").unwrap();

    let missing_task_batch = PendingApprovalBatch {
        id: "batch_missing_task".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "nonexistent_task".into(),
        task_name: "DeletedTask".into(),
        created_at: Utc::now(),
        reason: "orphan batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![show_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&missing_task_batch).await.unwrap();

    let err = coord
        .approve_pending_batch(&missing_task_batch.id)
        .await
        .expect_err("approve_pending_batch must fail closed when task is missing");
    assert!(
        err.to_string().contains("不存在"),
        "unexpected error for missing task: {}",
        err
    );
    assert!(strm_file.exists(), "missing task must not delete STRM file");
    assert!(
        folder_strm.exists(),
        "missing task must not delete folder subtree"
    );
    assert!(db
        .get_pending_approval(&missing_task_batch.id)
        .await
        .unwrap()
        .is_some());

    let spawn_err = coord
        .spawn_approve_pending_batch_with_selection(&missing_task_batch.id, None)
        .await
        .expect_err("spawn_approve_pending_batch_with_selection must also fail closed");
    assert!(spawn_err.to_string().contains("不存在"));

    let mut empty_roots_task = make_test_meta_task("", &strm_dir, tmp.path());
    empty_roots_task.id = "task_empty_roots".into();
    empty_roots_task.name = "EmptyRootsTask".into();
    empty_roots_task.strm_output_dir.clear();
    empty_roots_task.folder_mappings.clear();
    db.upsert_task(&empty_roots_task).await.unwrap();

    let empty_roots_batch = PendingApprovalBatch {
        id: "batch_empty_roots".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: empty_roots_task.id.clone(),
        task_name: empty_roots_task.name.clone(),
        created_at: Utc::now(),
        reason: "empty roots batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![show_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&empty_roots_batch).await.unwrap();

    let err_empty = coord
        .approve_pending_batch(&empty_roots_batch.id)
        .await
        .expect_err("approve_pending_batch must fail closed when effective_roots is empty");
    assert!(
        err_empty.to_string().contains("STRM 输出目录"),
        "unexpected error for empty roots: {}",
        err_empty
    );
    assert!(strm_file.exists());
    assert!(folder_strm.exists());
    assert!(db
        .get_pending_approval(&empty_roots_batch.id)
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_on_unhealthy_mount_check() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_mount_guard.db")).unwrap();
    let missing_sign_file = tmp.path().join("missing_mount_marker.txt");

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.mount_checks.push(CloudStatusRule {
        id: "mc_fail".into(),
        name: "BrokenMount".into(),
        enabled: true,
        sign_file: missing_sign_file.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let strm_file = strm_dir.join("Protected.strm");
    std::fs::write(&strm_file, "/mnt/Protected.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, tmp.path());
    task.id = "task_mount_guard".into();
    task.name = "MountGuardTask".into();
    task.mount_check_group_id = "mc_fail".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_mount_guard".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "mount drop breaker".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let err = coord
        .approve_pending_batch(&batch.id)
        .await
        .expect_err("unhealthy mount check must block approval execution");
    assert!(
        err.to_string().contains("掉盘检测"),
        "unexpected mount guard error: {}",
        err
    );
    assert!(
        strm_file.exists(),
        "local STRM file must remain untouched when mount check fails"
    );
    assert!(
        db.get_pending_approval(&batch.id).await.unwrap().is_some(),
        "pending approval row must remain intact when mount check fails"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_skips_restored_items_from_cloud_index() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_cloud_reverify.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let drive = DriveRecord {
        drive_id: "drv_reverify".into(),
        account_id: "acc_reverify".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ReverifyDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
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
            id: "dir_movies".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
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
            id: "vid_restored".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_movies".into(),
            name: "RestoredMovie.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: "md5_restored".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_restored_show".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_movies".into(),
            name: "RestoredShow".into(),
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
            id: "vid_show_ep1".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_restored_show".into(),
            name: "Ep01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: "md5_ep1".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let strm_dir = tmp.path().join("strm");
    let restored_show_dir = strm_dir.join("RestoredShow");
    let absent_show_dir = strm_dir.join("AbsentShow");
    std::fs::create_dir_all(&restored_show_dir).unwrap();
    std::fs::create_dir_all(&absent_show_dir).unwrap();

    let restored_strm = strm_dir.join("RestoredMovie.strm");
    let absent_strm = strm_dir.join("AbsentMovie.strm");
    let restored_show_ep = restored_show_dir.join("Ep01.strm");
    let absent_show_ep = absent_show_dir.join("OldEp.strm");
    std::fs::write(&restored_strm, "/mnt/RestoredMovie.mkv").unwrap();
    std::fs::write(&absent_strm, "/mnt/AbsentMovie.mkv").unwrap();
    std::fs::write(&restored_show_ep, "/mnt/RestoredShow/Ep01.mkv").unwrap();
    std::fs::write(&absent_show_ep, "/mnt/AbsentShow/OldEp.mkv").unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, tmp.path());
    task.id = "task_cloud_reverify".into();
    task.name = "CloudReverifyTask".into();
    task.cloud_monitor_path = "/ReverifyDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_cloud_reverify".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "stale breaker batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            restored_strm.to_string_lossy().to_string(),
            absent_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![
            restored_show_dir.to_string_lossy().to_string(),
            absent_show_dir.to_string_lossy().to_string(),
        ],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert!(
        restored_strm.exists(),
        "restored cloud STRM must not be deleted"
    );
    assert!(
        restored_show_ep.exists(),
        "folder with restored cloud media must not be deleted"
    );
    assert!(
        !absent_strm.exists(),
        "genuinely absent STRM must be deleted"
    );
    assert!(
        !absent_show_dir.exists(),
        "genuinely absent folder must be deleted"
    );
    assert!(
        stats
            .sample_actions
            .iter()
            .any(|a| a.contains("跳过已恢复 STRM") && a.contains("RestoredMovie.strm")),
        "sample_actions must log skipped STRM: {:?}",
        stats.sample_actions
    );
    assert!(
        stats
            .sample_actions
            .iter()
            .any(|a| a.contains("跳过已恢复目录") && a.contains("RestoredShow")),
        "sample_actions must log skipped folder: {:?}",
        stats.sample_actions
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_skips_restored_items_from_local_mount() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_local_reverify.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(mount_dir.join("RestoredDir")).unwrap();
    std::fs::write(mount_dir.join("RestoredLocal.mkv"), b"video").unwrap();
    std::fs::write(mount_dir.join("RestoredDir").join("Ep01.mkv"), b"video").unwrap();

    let restored_dir_strm = strm_dir.join("RestoredDir");
    let absent_dir_strm = strm_dir.join("AbsentDir");
    std::fs::create_dir_all(&restored_dir_strm).unwrap();
    std::fs::create_dir_all(&absent_dir_strm).unwrap();

    let restored_strm = strm_dir.join("RestoredLocal.strm");
    let absent_strm = strm_dir.join("AbsentLocal.strm");
    let restored_ep = restored_dir_strm.join("Ep01.strm");
    let absent_ep = absent_dir_strm.join("Old.strm");
    std::fs::write(&restored_strm, "/mnt/RestoredLocal.mkv").unwrap();
    std::fs::write(&absent_strm, "/mnt/AbsentLocal.mkv").unwrap();
    std::fs::write(&restored_ep, "/mnt/RestoredDir/Ep01.mkv").unwrap();
    std::fs::write(&absent_ep, "/mnt/AbsentDir/Old.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_local_reverify".into();
    task.name = "LocalReverifyTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_local_reverify".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "local mount stale batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            restored_strm.to_string_lossy().to_string(),
            absent_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![
            restored_dir_strm.to_string_lossy().to_string(),
            absent_dir_strm.to_string_lossy().to_string(),
        ],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert!(restored_strm.exists());
    assert!(restored_ep.exists());
    assert!(!absent_strm.exists());
    assert!(!absent_dir_strm.exists());
    assert!(stats
        .sample_actions
        .iter()
        .any(|a| a.contains("跳过已恢复 STRM") && a.contains("RestoredLocal.strm")));
    assert!(stats
        .sample_actions
        .iter()
        .any(|a| a.contains("跳过已恢复目录") && a.contains("RestoredDir")));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_confines_strm_paths_to_effective_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_strm_confine.db")).unwrap();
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
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let confined_strm = strm_dir.join("Allowed.strm");
    let outside_strm = outside_dir.join("Outside.strm");
    let traversal_target = outside_dir.join("Traversal.strm");
    std::fs::write(&confined_strm, "/mnt/Allowed.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/Outside.mkv").unwrap();
    std::fs::write(&traversal_target, "/mnt/Traversal.mkv").unwrap();

    let traversal_path = strm_dir.join("..").join("outside").join("Traversal.strm");

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_strm_confine".into();
    task.name = "StrmConfineTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_strm_confine".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "strm confinement test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            confined_strm.to_string_lossy().to_string(),
            outside_strm.to_string_lossy().to_string(),
            traversal_path.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!confined_strm.exists());
    assert!(
        outside_strm.exists(),
        "out-of-root STRM path must never be deleted"
    );
    assert!(
        traversal_target.exists(),
        "dot-dot traversal STRM path escaping root must never be deleted"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_uses_direct_folder_delete_fastpath_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_fastpath_flag.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let folder_no_fastpath = strm_dir.join("ShowSlow");
    let folder_with_fastpath = strm_dir.join("ShowFast");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&folder_no_fastpath).unwrap();
    std::fs::create_dir_all(&folder_with_fastpath).unwrap();
    std::fs::write(
        folder_no_fastpath.join("Ep01.strm"),
        "/mnt/ShowSlow/Ep01.mkv",
    )
    .unwrap();
    std::fs::write(
        folder_with_fastpath.join("Ep01.strm"),
        "/mnt/ShowFast/Ep01.mkv",
    )
    .unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_fastpath_flag".into();
    task.name = "FastpathFlagTask".into();
    task.clean_empty_folders = true;
    task.direct_folder_delete_fastpath = false;
    db.upsert_task(&task).await.unwrap();

    let batch_slow = PendingApprovalBatch {
        id: "batch_fastpath_off".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "fastpath disabled".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![folder_no_fastpath.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_slow).await.unwrap();

    let stats_slow = coord.approve_pending_batch(&batch_slow.id).await.unwrap();
    assert_eq!(stats_slow.strm_deleted, 1);
    assert_eq!(
        stats_slow.folders_fast_deleted, 0,
        "direct fastpath must not run when task.direct_folder_delete_fastpath is false"
    );

    task.clean_empty_folders = false;
    task.direct_folder_delete_fastpath = true;
    db.upsert_task(&task).await.unwrap();

    let batch_fast = PendingApprovalBatch {
        id: "batch_fastpath_on".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "fastpath enabled".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![folder_with_fastpath.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_fast).await.unwrap();

    let stats_fast = coord.approve_pending_batch(&batch_fast.id).await.unwrap();
    assert_eq!(stats_fast.strm_deleted, 1);
    assert_eq!(
        stats_fast.folders_fast_deleted, 1,
        "direct fastpath must run when task.direct_folder_delete_fastpath is true"
    );
    assert!(!folder_with_fastpath.exists());

    coord.shutdown_log_writer().await;
}
