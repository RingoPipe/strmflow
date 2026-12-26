use super::super::*;
use crate::models::*;

#[tokio::test]
async fn test_full_sync_empty_tree_idempotent_rerun_filters_and_force_overwrite() {
    let (tmp, db, coord) = open_test_coordinator("full_sync_empty_idem.db");
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let acc = make_test_oauth_account("acc_fs_edge", "FsEdge", "fs@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = build_test_drive_record("drv_fs_edge", &acc.id, "EdgeDrive", "tok_fs_1");
    db.upsert_drive(&drive).await.unwrap();
    // Seed an empty indexed tree containing only the monitored root folder.
    db.replace_drive_tree(
        &drive,
        &[make_test_dir_node(
            "drv_fs_edge",
            "dir_root",
            "drv_fs_edge",
            "Movies",
            100,
        )],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token("drv_fs_edge", "tok_fs_1")
        .await
        .unwrap();

    let mut task = make_test_meta_task("drv_fs_edge", &strm_dir, &mount_dir);
    task.id = "task_fs_edge".into();
    task.name = "FsEdgeTask".into();
    task.cloud_monitor_path = "/EdgeDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_root".into();
    task.download_missing_meta = false;
    task.strm_exts = ".mkv,.m2ts".into();
    task.min_video_size_mb = 10;
    task.exclude_keywords = "sample;trailer".into();
    task.skip_bdmv_fragments = true;
    db.upsert_task(&task).await.unwrap();

    let empty_rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert_eq!(empty_rep.strm_created, 0);
    assert_eq!(empty_rep.strm_updated, 0);
    assert_eq!(empty_rep.strm_deleted, 0);
    assert!(empty_rep.errors.is_empty());

    // Populate a valid movie alongside files filtered by size, keyword, and BDMV fragment rules.
    let nodes = vec![
        make_test_dir_node("drv_fs_edge", "dir_root", "drv_fs_edge", "Movies", 100),
        make_test_dir_node("drv_fs_edge", "dir_disc", "dir_root", "DiscMovie", 100),
        make_test_dir_node("drv_fs_edge", "dir_bdmv", "dir_disc", "BDMV", 100),
        make_test_dir_node("drv_fs_edge", "dir_stream", "dir_bdmv", "STREAM", 100),
        make_test_file_node(
            "drv_fs_edge",
            "f_valid",
            "dir_root",
            "ValidMovie.mkv",
            50 * 1024 * 1024,
            "md5_valid",
            100,
        ),
        make_test_file_node(
            "drv_fs_edge",
            "f_small",
            "dir_root",
            "TooSmall.mkv",
            2 * 1024 * 1024,
            "md5_small",
            100,
        ),
        make_test_file_node(
            "drv_fs_edge",
            "f_sample",
            "dir_root",
            "Movie.Sample.mkv",
            50 * 1024 * 1024,
            "md5_sample",
            100,
        ),
        make_test_file_node(
            "drv_fs_edge",
            "f_bdmv",
            "dir_stream",
            "00001.m2ts",
            50 * 1024 * 1024,
            "md5_bdmv",
            100,
        ),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let first_rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert_eq!(first_rep.strm_created, 1);
    assert_eq!(first_rep.strm_deleted, 0);
    assert!(strm_dir.join("ValidMovie.strm").exists());
    assert!(!strm_dir.join("TooSmall.strm").exists());
    assert!(!strm_dir.join("Movie.Sample.strm").exists());
    assert!(!strm_dir.join("DiscMovie").exists());

    // Idempotent second run must skip the unchanged STRM without recreating or deleting.
    let second_rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert_eq!(second_rep.strm_created, 0);
    assert_eq!(second_rep.strm_updated, 0);
    assert_eq!(second_rep.strm_deleted, 0);
    assert!(second_rep.errors.is_empty());

    // Drifted STRM content is automatically repaired on the next full sync (strm_updated == 1).
    let valid_strm = strm_dir.join("ValidMovie.strm");
    let expected_content = std::fs::read_to_string(&valid_strm).unwrap();
    std::fs::write(&valid_strm, "/stale/path.mkv").unwrap();

    let repair_rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert_eq!(repair_rep.strm_created, 0);
    assert_eq!(repair_rep.strm_updated, 1);
    assert_eq!(
        std::fs::read_to_string(&valid_strm).unwrap(),
        expected_content
    );

    // With force_overwrite_strm=true, even an already-matching STRM is rewritten cleanly.
    task.force_overwrite_strm = true;
    db.upsert_task(&task).await.unwrap();
    let overwrite_rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert_eq!(overwrite_rep.strm_created + overwrite_rep.strm_updated, 1);
    assert_eq!(
        std::fs::read_to_string(&valid_strm).unwrap(),
        expected_content
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_full_sync_error_propagation_missing_task_missing_drive_and_unhealthy_mount() {
    let (tmp, db, coord) = open_test_coordinator("full_sync_errors.db");
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Non-existent task ID returns an error cleanly.
    let err_missing_task = coord
        .run_task_full_sync("task_missing", SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap_err();
    assert!(err_missing_task.to_string().contains("task_missing"));

    // Task pointing to a missing drive returns an error cleanly.
    let mut orphan_task = make_test_meta_task("drv_missing", &strm_dir, &mount_dir);
    orphan_task.id = "task_missing_drive".into();
    orphan_task.name = "MissingDriveTask".into();
    orphan_task.download_missing_meta = false;
    db.upsert_task(&orphan_task).await.unwrap();

    let err_missing_drive = coord
        .run_task_full_sync(&orphan_task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap_err();
    assert!(
        !err_missing_drive.to_string().is_empty(),
        "missing drive must return a descriptive error"
    );

    // Unhealthy mount check must abort before modifying or deleting pre-existing local STRMs.
    let mut cfg = AppConfig::default();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mc_missing_sign".into(),
        name: "MissingSignRule".into(),
        enabled: true,
        sign_file: tmp
            .path()
            .join("nonexistent_sign.txt")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_oauth_account("acc_mc", "McAcc", "mc@test.local", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = build_test_drive_record("drv_mc", &acc.id, "McDrive", "tok_mc");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[make_test_dir_node(
            "drv_mc", "dir_m", "drv_mc", "Movies", 10,
        )],
    )
    .await
    .unwrap();

    let preserved_strm = strm_dir.join("Preserved.strm");
    std::fs::write(&preserved_strm, "/mnt/Movies/Preserved.mkv").unwrap();

    let mut guarded_task = make_test_meta_task("drv_mc", &strm_dir, &mount_dir);
    guarded_task.id = "task_mc_fail".into();
    guarded_task.name = "MountCheckFailTask".into();
    guarded_task.cloud_monitor_path = "/McDrive/Movies".into();
    guarded_task.cloud_monitor_folder_id = "dir_m".into();
    guarded_task.mount_check_group_id = "mc_missing_sign".into();
    guarded_task.download_missing_meta = false;
    db.upsert_task(&guarded_task).await.unwrap();

    let mount_err = coord
        .run_task_full_sync(&guarded_task.id, SyncTriggerMode::FullTree, false, false)
        .await;
    assert!(
        mount_err.is_err(),
        "full sync must abort when mount health check fails"
    );
    assert!(
        preserved_strm.exists(),
        "pre-existing STRM file must not be deleted when mount health check fails"
    );

    coord.shutdown_log_writer().await;
}
