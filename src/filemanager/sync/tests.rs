use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;

#[tokio::test]
async fn test_local_organize_dry_run_and_execute_protects_show_root_meta() {
    let tmp =
        std::env::temp_dir().join(format!("strmflow_fm_org_{}", uuid::Uuid::new_v4().simple()));
    let db_path = tmp.join("data").join("test.db");
    let media_root = tmp.join("media");
    let show = media_root.join("ShowA");
    let s1 = show.join("Season 1");
    let dead = media_root.join("DeadShow");
    let empty = media_root.join("EmptyFolder").join("SubEmpty");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&dead).unwrap();
    std::fs::create_dir_all(&empty).unwrap();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-org".into(),
        name: "Media".into(),
        path: media_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Surviving media + show root poster (must be kept!)
    std::fs::write(s1.join("E01.strm"), "/mnt/ShowA/S01E01.mkv").unwrap();
    std::fs::write(show.join("tvshow.nfo"), "<tvshow/>").unwrap();
    // Orphan metadata in dead show (should be cleaned)
    std::fs::write(dead.join("E01.nfo"), "<episode/>").unwrap();
    // 0-byte empty file (should be cleaned)
    std::fs::write(media_root.join("broken.tmp"), b"").unwrap();

    let dry = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: media_root.to_string_lossy().to_string(),
            dry_run: true,
            clean_empty_dirs: true,
            clean_orphan_metas: true,
            clean_zero_files: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(dry.zero_files, 1);
    assert_eq!(dry.orphan_metas, 1);
    assert_eq!(dry.empty_dirs, 3); // SubEmpty, EmptyFolder, DeadShow (becomes empty after E01.nfo removed)
    assert!(dead.join("E01.nfo").exists());

    let exec = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: media_root.to_string_lossy().to_string(),
            dry_run: false,
            clean_empty_dirs: true,
            clean_orphan_metas: true,
            clean_zero_files: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(exec.deleted_total, 5);
    assert!(show.join("tvshow.nfo").exists());
    assert!(s1.join("E01.strm").exists());
    assert!(!dead.exists());
    assert!(!media_root.join("EmptyFolder").exists());
    assert!(!media_root.join("broken.tmp").exists());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn test_fm_sync_selected_dry_run_and_meta_conflict_policy() {
    let tmp = std::env::temp_dir().join(format!(
        "strmflow_fm_sync_{}",
        uuid::Uuid::new_v4().simple()
    ));
    let db_path = tmp.join("data").join("test.db");
    let mount_dir = tmp.join("mount");
    let out_dir = tmp.join("out");
    std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();

    // Mount source metadata & existing local metadata with different content & size
    std::fs::write(mount_dir.join("ShowA/E01.nfo"), "<cloud-new-nfo-v2/>").unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-old/>").unwrap();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-mount".into(),
        name: "Mount".into(),
        path: mount_dir.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    db.upsert_account(&GoogleAccount {
        id: "acc1".into(),
        name: "test".into(),
        email: "t@example.com".into(),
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
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv1".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "anime".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "dir-show".into(),
        drive_id: "drv1".into(),
        parent_id: "drv1".into(),
        name: "ShowA".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "vid-1".into(),
        drive_id: "drv1".into(),
        parent_id: "dir-show".into(),
        name: "E01.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 200 * 1024 * 1024,
        md5_checksum: String::new(),
        modified_time: 2000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "nfo-1".into(),
        drive_id: "drv1".into(),
        parent_id: "dir-show".into(),
        name: "E01.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 19,
        md5_checksum: String::new(),
        modified_time: 2000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    })
    .await
    .unwrap();

    // 1) Dry-run with CloudOverwrite must NOT touch disk
    let dry = sync_selected_from_cloud(
        &coord,
        &FmSyncSelectedReq {
            drive_id: "drv1".into(),
            item_ids: vec!["dir-show".into()],
            task_id: String::new(),
            output_dir: out_dir.to_string_lossy().to_string(),
            local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
            dry_run: true,
            strm_mode: Some(StrmMode::Local),
            cloud_link_type: None,
            cloud_base_url: None,
            cloud_url_suffix: None,
            strm_strip_prefix: None,
            strm_exts: Some(".mkv".into()),
            min_video_size_mb: Some(10),
            exclude_keywords: None,
            skip_bdmv_fragments: Some(true),
            force_overwrite_strm: Some(false),
            download_missing_meta: Some(true),
            meta_download_source: Some(MetaDownloadSource::LocalMount),
            meta_exts: Some(".nfo".into()),
            conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
            upload_meta_whitelist: None,
            notify_emby: false,
            notify_rclone: false,
            concurrency: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(dry.strm_created, 1);
    assert_eq!(dry.meta_downloaded, 1);
    assert!(!out_dir.join("ShowA/E01.strm").exists());
    assert_eq!(
        std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
        "<local-old/>"
    );

    // 2) Real run with KeepLocal creates STRM but preserves local NFO
    let keep_res = sync_selected_from_cloud(
        &coord,
        &FmSyncSelectedReq {
            drive_id: "drv1".into(),
            item_ids: vec!["dir-show".into()],
            task_id: String::new(),
            output_dir: out_dir.to_string_lossy().to_string(),
            local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
            dry_run: false,
            strm_mode: Some(StrmMode::Local),
            cloud_link_type: None,
            cloud_base_url: None,
            cloud_url_suffix: None,
            strm_strip_prefix: None,
            strm_exts: Some(".mkv".into()),
            min_video_size_mb: Some(10),
            exclude_keywords: None,
            skip_bdmv_fragments: Some(true),
            force_overwrite_strm: Some(false),
            download_missing_meta: Some(true),
            meta_download_source: Some(MetaDownloadSource::LocalMount),
            meta_exts: Some(".nfo".into()),
            conflict_policy: Some(MetaConflictPolicy::KeepLocal),
            upload_meta_whitelist: None,
            notify_emby: false,
            notify_rclone: false,
            concurrency: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(keep_res.strm_created, 1);
    assert_eq!(keep_res.meta_downloaded, 0);
    assert!(out_dir.join("ShowA/E01.strm").exists());
    assert_eq!(
        std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
        "<local-old/>"
    );

    // 3) Real run with CloudOverwrite overwrites local NFO from mount
    let ov_res = sync_selected_from_cloud(
        &coord,
        &FmSyncSelectedReq {
            drive_id: "drv1".into(),
            item_ids: vec!["dir-show".into()],
            task_id: String::new(),
            output_dir: out_dir.to_string_lossy().to_string(),
            local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
            dry_run: false,
            strm_mode: Some(StrmMode::Local),
            cloud_link_type: None,
            cloud_base_url: None,
            cloud_url_suffix: None,
            strm_strip_prefix: None,
            strm_exts: Some(".mkv".into()),
            min_video_size_mb: Some(10),
            exclude_keywords: None,
            skip_bdmv_fragments: Some(true),
            force_overwrite_strm: Some(false),
            download_missing_meta: Some(true),
            meta_download_source: Some(MetaDownloadSource::LocalMount),
            meta_exts: Some(".nfo".into()),
            conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
            upload_meta_whitelist: None,
            notify_emby: false,
            notify_rclone: false,
            concurrency: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(ov_res.meta_downloaded, 1);
    assert_eq!(
        std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
        "<cloud-new-nfo-v2/>"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn test_fm_sync_and_transfer_items_contain_traversal_drive_nodes() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let strm_parent = tmp.path().join("strm_out");
    let strm_sub = strm_parent.join("sub");
    let dl_parent = tmp.path().join("dl_out");
    let dl_sub = dl_parent.join("sub");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&strm_sub).unwrap();
    std::fs::create_dir_all(&dl_sub).unwrap();

    let db = Database::open(&data_dir.join("fm_sec.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-strm".into(),
        name: "StrmSub".into(),
        path: strm_sub.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-dl".into(),
        name: "DlSub".into(),
        path: dl_sub.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc-sec".into(),
        name: "SecAcc".into(),
        email: "sec@local".into(),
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
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv-sec".into(),
        account_id: "acc-sec".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "SecDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let nodes = vec![
        CloudNode {
            id: "node-bs".into(),
            drive_id: "drv-sec".into(),
            parent_id: "drv-sec".into(),
            name: r"..\canary_escape_bs.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir-dd".into(),
            drive_id: "drv-sec".into(),
            parent_id: "drv-sec".into(),
            name: "..".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "node-dd".into(),
            drive_id: "drv-sec".into(),
            parent_id: "dir-dd".into(),
            name: "canary_escape_dd.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // 1) sync_selected must never write outside strm_out/sub
    let sync_res = sync_selected_from_cloud(
        &coord,
        &FmSyncSelectedReq {
            drive_id: "drv-sec".into(),
            item_ids: vec!["node-bs".into(), "node-dd".into()],
            task_id: String::new(),
            output_dir: strm_sub.to_string_lossy().to_string(),
            local_mount_root: None,
            dry_run: false,
            strm_mode: Some(StrmMode::Local),
            cloud_link_type: None,
            cloud_base_url: None,
            cloud_url_suffix: None,
            strm_strip_prefix: None,
            strm_exts: Some(".mkv".into()),
            min_video_size_mb: Some(0),
            exclude_keywords: None,
            skip_bdmv_fragments: Some(true),
            force_overwrite_strm: Some(false),
            download_missing_meta: Some(false),
            meta_download_source: None,
            meta_exts: Some(".nfo".into()),
            conflict_policy: None,
            upload_meta_whitelist: None,
            notify_emby: false,
            notify_rclone: false,
            concurrency: None,
        },
    )
    .await
    .unwrap();

    assert!(
        !strm_parent.join("canary_escape_bs.strm").exists(),
        "backslash traversal must not escape strm_out/sub"
    );
    assert!(
        !strm_parent.join("canary_escape_dd.strm").exists(),
        "dotdot folder traversal must not escape strm_out/sub"
    );
    assert_eq!(sync_res.strm_created, 2);
    assert!(strm_sub.join("..\u{FF3C}canary_escape_bs.strm").exists());
    assert!(strm_sub
        .join("\u{FF0E}\u{FF0E}")
        .join("canary_escape_dd.strm")
        .exists());

    // 2) transfer_items with a symlink trap inside dl_sub must reject and increment failed
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tmp.path().join("outside_dl");
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, dl_sub.join("\u{FF0E}\u{FF0E}")).unwrap();

        let xfer = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "gdrive".into(),
                src_drive_id: "drv-sec".into(),
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_folder_id: String::new(),
                dst_path: dl_sub.to_string_lossy().to_string(),
                item_ids: vec!["dir-dd".into()],
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap();
        assert!(
            xfer.failed >= 1,
            "transfer_items must reject symlink escape and increment failed"
        );
        assert!(
            !outside.join("canary_escape_dd.mkv").exists(),
            "transfer_items must never write outside dst_dir"
        );
        assert!(!dl_parent.join("canary_escape_dd.mkv").exists());
    }
}

#[tokio::test]
async fn test_compare_cloud_vs_local_strm_preserves_allowed_roots_and_data_dir_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("app_data");
    let allowed_root = tmp.path().join("allowed_strm");
    let outside_root = tmp.path().join("outside_strm");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(allowed_root.join("ShowA")).unwrap();
    std::fs::create_dir_all(&outside_root).unwrap();
    std::fs::write(
        allowed_root.join("ShowA").join("S01E01.strm"),
        "/mnt/ShowA/S01E01.mkv",
    )
    .unwrap();

    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-allowed".into(),
        name: "Allowed".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv-cmp".into(),
        account_id: "acc-cmp".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: "drv-cmp".into(),
                parent_id: "drv-cmp".into(),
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
                id: "vid-1".into(),
                drive_id: "drv-cmp".into(),
                parent_id: "dir-show".into(),
                name: "S01E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: "m1".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    // Allowed root succeeds and matches the existing .strm file.
    let ok_resp = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv-cmp".into(),
            folder_id: "drv-cmp".into(),
            task_id: String::new(),
            local_strm_dir: allowed_root.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ok_resp.matched_count, 1);
    assert!(ok_resp.missing_local.is_empty());

    // Outside root must be denied.
    let err_outside = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv-cmp".into(),
            folder_id: "drv-cmp".into(),
            task_id: String::new(),
            local_strm_dir: outside_root.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&err_outside.to_string()));

    // Application data_dir must be denied.
    let err_data = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv-cmp".into(),
            folder_id: "drv-cmp".into(),
            task_id: String::new(),
            local_strm_dir: data_dir.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&err_data.to_string()));
}

#[test]
fn test_resolve_sync_task_and_paths_selects_matching_mapping_and_applies_overrides() {
    use super::cloud_sync::{build_adhoc_sync_task, resolve_sync_task_and_paths};
    use crate::models::{
        AppConfig, CloudLinkType, DriveRecord, MetaConflictPolicy, StrmMode, TaskFolderMapping,
    };
    use std::path::PathBuf;

    let drive = DriveRecord {
        drive_id: "drv-1".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
    };
    let cfg = AppConfig::default();
    let mut task = build_adhoc_sync_task(&drive, &cfg, "/strm_root");
    task.id = "t-1".into();
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/Movies".into(),
            cloud_folder_id: String::new(),
            local_mount_path: "/mnt/movies".into(),
            strm_sub_dir: "Movies".into(),
        },
        TaskFolderMapping {
            cloud_path: "/TV".into(),
            cloud_folder_id: String::new(),
            local_mount_path: "/mnt/tv".into(),
            strm_sub_dir: "TV".into(),
        },
    ];

    let req = FmSyncSelectedReq {
        drive_id: "drv-1".into(),
        item_ids: vec!["node-tv".into()],
        task_id: "t-1".into(),
        output_dir: String::new(),
        dry_run: true,
        local_mount_root: Some("  /mnt/override  ".into()),
        strm_mode: Some(StrmMode::Cloud),
        cloud_link_type: Some(CloudLinkType::Alist),
        cloud_base_url: Some("  https://cdn.example.com/  ".into()),
        cloud_url_suffix: Some("  ?raw=1  ".into()),
        strm_strip_prefix: Some("  /MediaDrive  ".into()),
        strm_exts: Some("  .mkv,.mp4  ".into()),
        min_video_size_mb: Some(50),
        exclude_keywords: Some("  sample,trailer  ".into()),
        skip_bdmv_fragments: Some(false),
        force_overwrite_strm: Some(true),
        download_missing_meta: Some(false),
        meta_download_source: None,
        meta_exts: Some("  .nfo,.jpg  ".into()),
        conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
        upload_meta_whitelist: Some("  .nfo  ".into()),
        concurrency: None,
        notify_rclone: false,
        notify_emby: false,
    };

    let (resolved_task, out_root, monitor_prefix) = resolve_sync_task_and_paths(
        &drive,
        &cfg,
        Some(task),
        "/MediaDrive/TV/ShowA/S01E01.mkv",
        &req,
    )
    .unwrap();

    assert_eq!(out_root, PathBuf::from("/strm_root/TV"));
    assert_eq!(monitor_prefix, "/MediaDrive/TV");
    assert_eq!(resolved_task.local_mount_root, "/mnt/override");
    assert_eq!(resolved_task.strm_mode, StrmMode::Cloud);
    assert_eq!(resolved_task.cloud_link_type, CloudLinkType::Alist);
    assert_eq!(resolved_task.cloud_base_url, "https://cdn.example.com/");
    assert_eq!(resolved_task.cloud_url_suffix, "?raw=1");
    assert_eq!(resolved_task.strm_strip_prefix, "/MediaDrive");
    assert_eq!(resolved_task.strm_exts, ".mkv,.mp4");
    assert_eq!(resolved_task.min_video_size_mb, 50);
    assert_eq!(resolved_task.exclude_keywords, "sample,trailer");
    assert!(!resolved_task.skip_bdmv_fragments);
    assert!(resolved_task.force_overwrite_strm);
    assert!(!resolved_task.download_missing_meta);
    assert_eq!(resolved_task.meta_exts, ".nfo,.jpg");
    assert_eq!(
        resolved_task.conflict_policy,
        MetaConflictPolicy::CloudOverwrite
    );
    assert_eq!(resolved_task.upload_meta_whitelist, ".nfo");
}

#[test]
fn test_resolve_sync_task_and_paths_adhoc_requires_output_dir() {
    use super::cloud_sync::resolve_sync_task_and_paths;
    use crate::models::{AppConfig, DriveRecord};
    use std::path::PathBuf;

    let drive = DriveRecord {
        drive_id: "drv-1".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: false,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
    };
    let cfg = AppConfig::default();
    let mut req = FmSyncSelectedReq {
        drive_id: "drv-1".into(),
        item_ids: vec![],
        task_id: String::new(),
        output_dir: "   ".into(),
        dry_run: true,
        local_mount_root: None,
        strm_mode: None,
        cloud_link_type: None,
        cloud_base_url: None,
        cloud_url_suffix: None,
        strm_strip_prefix: None,
        strm_exts: None,
        min_video_size_mb: None,
        exclude_keywords: None,
        skip_bdmv_fragments: None,
        force_overwrite_strm: None,
        download_missing_meta: None,
        meta_download_source: None,
        meta_exts: None,
        conflict_policy: None,
        upload_meta_whitelist: None,
        concurrency: None,
        notify_rclone: false,
        notify_emby: false,
    };
    assert!(resolve_sync_task_and_paths(&drive, &cfg, None, "", &req).is_err());

    req.output_dir = " /tmp/adhoc_out ".into();
    let (adhoc_task, out_root, monitor_prefix) =
        resolve_sync_task_and_paths(&drive, &cfg, None, "", &req).unwrap();
    assert_eq!(adhoc_task.id, "fm-adhoc");
    assert_eq!(out_root, PathBuf::from("/tmp/adhoc_out"));
    assert_eq!(monitor_prefix, "/MediaDrive");
}

#[test]
fn test_resolve_candidate_rel_path_and_check_local_meta_same_content() {
    use super::cloud_plan::{check_local_meta_same_content, resolve_candidate_rel_path};
    use crate::models::CloudNode;

    assert_eq!(
        resolve_candidate_rel_path(
            "/MediaDrive/TV/Show/ep1.mkv",
            "/MediaDrive/TV",
            "MediaDrive"
        ),
        "Show/ep1.mkv"
    );
    assert_eq!(
        resolve_candidate_rel_path("/MediaDrive/Other/ep2.mkv", "/MediaDrive/TV", "MediaDrive"),
        "Other/ep2.mkv"
    );

    let tmp = tempfile::TempDir::new().unwrap();
    let file_path = tmp.path().join("movie.nfo");
    let content = b"<movie><title>Test</title></movie>";
    std::fs::write(&file_path, content).unwrap();
    let expected_md5 = crate::metadata::compute_file_md5(&file_path).unwrap();

    let mut node = CloudNode {
        id: "n-1".into(),
        drive_id: "drv-1".into(),
        parent_id: "root".into(),
        name: "movie.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: content.len() as i64,
        md5_checksum: expected_md5.to_uppercase(),
        modified_time: 1000,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    assert!(check_local_meta_same_content(&file_path, &node));

    node.md5_checksum = "00000000000000000000000000000000".into();
    assert!(!check_local_meta_same_content(&file_path, &node));

    // When MD5 is empty, falls back to exact byte length comparison
    node.md5_checksum.clear();
    assert!(check_local_meta_same_content(&file_path, &node));
    node.size += 1;
    assert!(!check_local_meta_same_content(&file_path, &node));

    // Missing file returns false
    assert!(!check_local_meta_same_content(
        &tmp.path().join("missing.nfo"),
        &node
    ));
}
