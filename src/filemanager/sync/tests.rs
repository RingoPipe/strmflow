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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

fn make_test_google_account(id: &str, enabled: bool, read_only_lock: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled,
        read_only_lock,
        created_at: chrono::Utc::now(),
    }
}

fn make_meta_upload_sync_req(
    drive_id: &str,
    out_dir: &std::path::Path,
    dry_run: bool,
    conflict_policy: MetaConflictPolicy,
) -> FmSyncSelectedReq {
    FmSyncSelectedReq {
        drive_id: drive_id.into(),
        item_ids: vec!["dir-show".into()],
        task_id: String::new(),
        output_dir: out_dir.to_string_lossy().to_string(),
        local_mount_root: None,
        dry_run,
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
        meta_download_source: Some(MetaDownloadSource::DriveApi),
        meta_exts: Some(".nfo".into()),
        conflict_policy: Some(conflict_policy),
        upload_meta_whitelist: Some(".nfo".into()),
        notify_emby: false,
        notify_rclone: false,
        concurrency: None,
    }
}

async fn spawn_mock_resumable_upload_server() -> (
    String,
    std::sync::Arc<parking_lot::Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    use axum::extract::{Path as AxumPath, Query, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{patch, put};
    use axum::Router;
    use std::collections::HashMap;
    use std::sync::Arc;

    #[derive(Clone)]
    struct MockUploadState {
        base_url: Arc<parking_lot::Mutex<String>>,
        auth_headers: Arc<parking_lot::Mutex<Vec<String>>>,
    }

    async fn handle_patch_upload(
        State(st): State<MockUploadState>,
        AxumPath(id): AxumPath<String>,
        Query(q): Query<HashMap<String, String>>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        if let Some(auth) = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            st.auth_headers.lock().push(auth.to_string());
        }
        if q.get("uploadType").map(String::as_str) == Some("resumable") {
            let mut resp_headers = HeaderMap::new();
            let loc = format!("{}/resumable/session/{}", *st.base_url.lock(), id);
            resp_headers.insert(axum::http::header::LOCATION, loc.parse().unwrap());
            return (StatusCode::OK, resp_headers, String::new());
        }
        (
            StatusCode::BAD_REQUEST,
            HeaderMap::new(),
            "expected resumable upload".to_string(),
        )
    }

    async fn handle_put_session(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
        let body = serde_json::json!({
            "id": id,
            "name": "E01.nfo",
            "mimeType": "text/xml",
            "parents": ["dir-show"],
            "size": "20",
            "modifiedTime": "2026-01-01T00:00:00Z"
        })
        .to_string();
        (StatusCode::OK, body)
    }

    let auth_headers = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let state = MockUploadState {
        base_url: Arc::new(parking_lot::Mutex::new(String::new())),
        auth_headers: Arc::clone(&auth_headers),
    };
    let app = Router::new()
        .route("/upload/drive/v3/files/:id", patch(handle_patch_upload))
        .route("/resumable/session/:id", put(handle_put_session))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    *state.base_url.lock() = base_url.clone();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base_url, auth_headers, handle)
}

#[tokio::test]
async fn test_fm_sync_readonly_primary_with_writable_pool_uploads_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-updated-nfo/>").unwrap();

    let (base_url, auth_headers, srv_handle) = spawn_mock_resumable_upload_server().await;

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let primary_ro = make_test_google_account("acc-primary-ro", true, true);
    let pool_writer = make_test_google_account("acc-pool-writer", true, false);
    gdrive
        .auth()
        .seed_access_token(&primary_ro.id, "tok_primary_ro");
    gdrive
        .auth()
        .seed_access_token(&pool_writer.id, "tok_pool_writer");

    db.upsert_account(&primary_ro).await.unwrap();
    db.upsert_account(&pool_writer).await.unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool-writable".into(),
        name: "Writable Pool".into(),
        description: String::new(),
        account_ids: vec![primary_ro.id.clone(), pool_writer.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 2,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let drive = DriveRecord {
        drive_id: "drv-ro-pool".into(),
        account_id: primary_ro.id.clone(),
        watch_account_id: String::new(),
        pool_id: "pool-writable".into(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "PoolDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: "drv-ro-pool".into(),
                parent_id: "drv-ro-pool".into(),
                name: "ShowA".into(),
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
                id: "nfo-1".into(),
                drive_id: "drv-ro-pool".into(),
                parent_id: "dir-show".into(),
                name: "E01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Dry run with LocalUpload previews the metadata upload when a writable pool account exists.
    let dry_local = sync_selected_from_cloud(
        &coord,
        &make_meta_upload_sync_req(
            "drv-ro-pool",
            &out_dir,
            true,
            MetaConflictPolicy::LocalUpload,
        ),
    )
    .await
    .unwrap();
    assert_eq!(dry_local.meta_uploaded, 1);
    assert_eq!(dry_local.succeeded, 1);
    assert_eq!(dry_local.failed, 0);
    assert_eq!(dry_local.skipped, 0);
    assert!(dry_local
        .messages
        .iter()
        .any(|m| m.contains("[↑回传元数据]") && m.contains("ShowA/E01.nfo")));
    assert!(auth_headers.lock().is_empty());

    // Dry run with NewerWins also previews the metadata upload when local mtime is newer.
    let dry_newer = sync_selected_from_cloud(
        &coord,
        &make_meta_upload_sync_req("drv-ro-pool", &out_dir, true, MetaConflictPolicy::NewerWins),
    )
    .await
    .unwrap();
    assert_eq!(dry_newer.meta_uploaded, 1);
    assert_eq!(dry_newer.succeeded, 1);
    assert_eq!(dry_newer.failed, 0);
    assert_eq!(dry_newer.skipped, 0);
    assert!(dry_newer
        .messages
        .iter()
        .any(|m| m.contains("[↑回传元数据]") && m.contains("ShowA/E01.nfo")));
    assert!(auth_headers.lock().is_empty());

    // Real run uploads through the writable pool account without invoking the read-only primary.
    let real_res = sync_selected_from_cloud(
        &coord,
        &make_meta_upload_sync_req(
            "drv-ro-pool",
            &out_dir,
            false,
            MetaConflictPolicy::LocalUpload,
        ),
    )
    .await
    .unwrap();
    srv_handle.abort();

    assert_eq!(real_res.meta_uploaded, 1);
    assert_eq!(real_res.succeeded, 1);
    assert_eq!(real_res.failed, 0);
    assert!(real_res.errors.is_empty());
    assert!(real_res
        .messages
        .iter()
        .any(|m| m.contains("[↑回传元数据]") && m.contains("ShowA/E01.nfo")));

    let seen = auth_headers.lock().clone();
    assert_eq!(seen, vec!["Bearer tok_pool_writer".to_string()]);
}

#[tokio::test]
async fn test_fm_sync_truly_readonly_drive_skips_metadata_uploads() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-updated-nfo/>").unwrap();

    let (base_url, auth_headers, srv_handle) = spawn_mock_resumable_upload_server().await;

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let primary_ro = make_test_google_account("acc-primary-ro", true, true);
    let pool_disabled = make_test_google_account("acc-pool-disabled", false, false);
    let pool_viewer = make_test_google_account("acc-pool-viewer", true, false);
    gdrive
        .auth()
        .seed_access_token(&primary_ro.id, "tok_primary_ro");
    gdrive
        .auth()
        .seed_access_token(&pool_disabled.id, "tok_pool_disabled");
    gdrive
        .auth()
        .seed_access_token(&pool_viewer.id, "tok_pool_viewer");

    db.upsert_account(&primary_ro).await.unwrap();
    db.upsert_account(&pool_disabled).await.unwrap();
    db.upsert_account(&pool_viewer).await.unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool-non-writable".into(),
        name: "Non-Writable Pool".into(),
        description: String::new(),
        account_ids: vec![pool_disabled.id.clone(), pool_viewer.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 2,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: pool_viewer.id.clone(),
        drive_id: "drv-truly-ro".into(),
        role: "viewer".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let drive = DriveRecord {
        drive_id: "drv-truly-ro".into(),
        account_id: primary_ro.id.clone(),
        watch_account_id: String::new(),
        pool_id: "pool-non-writable".into(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ReadOnlyDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: "drv-truly-ro".into(),
                parent_id: "drv-truly-ro".into(),
                name: "ShowA".into(),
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
                id: "nfo-1".into(),
                drive_id: "drv-truly-ro".into(),
                parent_id: "dir-show".into(),
                name: "E01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    for policy in [
        MetaConflictPolicy::LocalUpload,
        MetaConflictPolicy::NewerWins,
    ] {
        for dry_run in [true, false] {
            let res = sync_selected_from_cloud(
                &coord,
                &make_meta_upload_sync_req("drv-truly-ro", &out_dir, dry_run, policy),
            )
            .await
            .unwrap();
            assert_eq!(res.meta_uploaded, 0);
            assert_eq!(res.failed, 0);
            assert_eq!(res.skipped, 1);
            assert!(res.errors.is_empty());
            assert!(res.messages.is_empty());
        }
    }

    srv_handle.abort();
    assert!(auth_headers.lock().is_empty());
}

#[tokio::test]
async fn test_plan_strm_and_metadata_ops_respects_has_writable_account() {
    use super::cloud_plan::{plan_strm_and_metadata_ops, SyncPlanInput};
    use super::cloud_sync::build_adhoc_sync_task;
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-updated-nfo/>").unwrap();

    let db = Database::open(&db_path).unwrap();
    let cfg = db.load_config().unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let drive = DriveRecord {
        drive_id: "drv-plan".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "PlanDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let mut base_task = build_adhoc_sync_task(&drive, &cfg, &out_dir.to_string_lossy());
    base_task.conflict_policy = MetaConflictPolicy::LocalUpload;
    base_task.meta_exts = ".nfo".into();
    base_task.upload_meta_whitelist = ".nfo".into();

    let node = CloudNode {
        id: "nfo-1".into(),
        drive_id: "drv-plan".into(),
        parent_id: "dir-show".into(),
        name: "E01.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 10,
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let allowed_roots = Arc::new(vec![
        crate::path_utils::canonicalize_clean(&out_dir).unwrap()
    ]);

    let writable_plan = plan_strm_and_metadata_ops(SyncPlanInput {
        coord: coord.clone(),
        allowed_roots: Arc::clone(&allowed_roots),
        out_root: out_dir.clone(),
        base_task: base_task.clone(),
        drive_name: drive.drive_name.clone(),
        monitor_prefix: "/PlanDrive".into(),
        has_writable_account: true,
        dry_run: false,
        candidates: vec![(node.clone(), "/PlanDrive/ShowA/E01.nfo".into())],
    })
    .await
    .unwrap();
    assert_eq!(writable_plan.pending_ups.len(), 1);
    assert_eq!(writable_plan.out.skipped, 0);

    let readonly_plan = plan_strm_and_metadata_ops(SyncPlanInput {
        coord,
        allowed_roots,
        out_root: out_dir,
        base_task,
        drive_name: drive.drive_name,
        monitor_prefix: "/PlanDrive".into(),
        has_writable_account: false,
        dry_run: false,
        candidates: vec![(node, "/PlanDrive/ShowA/E01.nfo".into())],
    })
    .await
    .unwrap();
    assert!(readonly_plan.pending_ups.is_empty());
    assert_eq!(readonly_plan.out.skipped, 1);
}

#[tokio::test]
async fn test_fm_sync_selected_waits_for_strm_dir_lock_and_locks_canonical_root() {
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();

    #[cfg(unix)]
    let sync_target_dir = {
        let alias = tmp.path().join("out_link");
        std::os::unix::fs::symlink(&out_dir, &alias).unwrap();
        alias
    };
    #[cfg(not(unix))]
    let sync_target_dir = out_dir.clone();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_google_account("acc-lock", true, false);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv-lock".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "LockDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: "ShowA".into(),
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
                id: "vid-1".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir-show".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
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

    let canonical_out = crate::path_utils::canonicalize_clean(&out_dir).unwrap();
    let held_guard = coord
        .lock_for_strm_dirs_cancellable(&[canonical_out], None)
        .await
        .unwrap();

    let mut req = make_meta_upload_sync_req(
        &drive.drive_id,
        &sync_target_dir,
        false,
        MetaConflictPolicy::KeepLocal,
    );
    req.download_missing_meta = Some(false);

    let coord_bg = coord.clone();
    let mut handle = tokio::spawn(async move { sync_selected_from_cloud(&coord_bg, &req).await });

    tokio::select! {
        res = &mut handle => {
            panic!("sync_selected_from_cloud completed while strm_dir_locks was held: {:?}", res);
        }
        _ = tokio::time::sleep(Duration::from_millis(80)) => {}
    }
    assert!(
        !out_dir.join("ShowA/E01.strm").exists(),
        "STRM file must not be written while strm_dir_locks is held"
    );

    drop(held_guard);
    let resp = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("sync_selected_from_cloud should resume after lock release")
        .unwrap()
        .unwrap();
    assert_eq!(resp.strm_created, 1);
    assert!(out_dir.join("ShowA/E01.strm").exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_fm_sync_selected_dry_run_bypasses_strm_dir_lock() {
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_google_account("acc-dry", true, false);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv-dry".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DryDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: "ShowA".into(),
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
                id: "vid-1".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir-show".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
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

    let canonical_out = crate::path_utils::canonicalize_clean(&out_dir).unwrap();
    let held_guard = coord
        .lock_for_strm_dirs_cancellable(&[out_dir.clone(), canonical_out], None)
        .await
        .unwrap();

    let mut req = make_meta_upload_sync_req(
        &drive.drive_id,
        &out_dir,
        true,
        MetaConflictPolicy::KeepLocal,
    );
    req.download_missing_meta = Some(false);

    let resp = tokio::time::timeout(
        Duration::from_secs(5),
        sync_selected_from_cloud(&coord, &req),
    )
    .await
    .expect("dry_run must bypass strm_dir_locks")
    .unwrap();
    assert!(resp.dry_run);
    assert_eq!(resp.strm_created, 1);
    assert!(!out_dir.join("ShowA/E01.strm").exists());

    drop(held_guard);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_fm_sync_selected_untokenized_meta_upload_refreshes_drive_node_count() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-updated-nfo/>").unwrap();

    let (base_url, _auth_headers, srv_handle) = spawn_mock_resumable_upload_server().await;

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let acc = make_test_google_account("acc-untok", true, false);
    gdrive.auth().seed_access_token(&acc.id, "tok_untok");
    db.upsert_account(&acc).await.unwrap();

    let mut drive = DriveRecord {
        drive_id: "drv-untok".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UntokDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: "ShowA".into(),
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
                id: "nfo-1".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir-show".into(),
                name: "E01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    // Seed a stale total_nodes count so fallback refresh_drive_node_count is directly observable.
    drive.total_nodes = 99;
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let res = sync_selected_from_cloud(
        &coord,
        &make_meta_upload_sync_req(
            &drive.drive_id,
            &out_dir,
            false,
            MetaConflictPolicy::LocalUpload,
        ),
    )
    .await
    .unwrap();
    srv_handle.abort();

    assert_eq!(res.meta_uploaded, 1);
    assert_eq!(res.failed, 0);
    assert!(res.errors.is_empty());

    let updated_node = db.get_node("nfo-1").await.unwrap().unwrap();
    assert_eq!(updated_node.size, 20);
    let updated_drive = db.get_drive(&drive.drive_id).await.unwrap().unwrap();
    assert_eq!(updated_drive.total_nodes, 2);

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_fm_sync_selected_releases_locks_before_tokenized_reconcile() {
    use axum::extract::{Path as AxumPath, Query, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, patch, put};
    use axum::Router;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();
    std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-updated-nfo/>").unwrap();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_google_account("acc-tok-ord", true, false);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv-tok-ord".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "TokOrderDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "10".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir-show".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: "ShowA".into(),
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
                id: "nfo-1".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir-show".into(),
                name: "E01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    #[derive(Clone)]
    struct ReconcileProbeState {
        base_url: Arc<parking_lot::Mutex<String>>,
        coord_slot: Arc<parking_lot::Mutex<Option<SyncCoordinator>>>,
        out_dir: std::path::PathBuf,
        drive_id: String,
        changes_called: Arc<AtomicBool>,
        strm_lock_free: Arc<AtomicBool>,
        drive_lock_free: Arc<AtomicBool>,
    }

    async fn handle_patch_upload(
        State(st): State<ReconcileProbeState>,
        AxumPath(id): AxumPath<String>,
        Query(q): Query<HashMap<String, String>>,
    ) -> impl IntoResponse {
        if q.get("uploadType").map(String::as_str) == Some("resumable") {
            let mut resp_headers = HeaderMap::new();
            let loc = format!("{}/resumable/session/{}", *st.base_url.lock(), id);
            resp_headers.insert(axum::http::header::LOCATION, loc.parse().unwrap());
            return (StatusCode::OK, resp_headers, String::new());
        }
        (
            StatusCode::BAD_REQUEST,
            HeaderMap::new(),
            "expected resumable upload".to_string(),
        )
    }

    async fn handle_put_session(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
        let body = serde_json::json!({
            "id": id,
            "name": "E01.nfo",
            "mimeType": "text/xml",
            "parents": ["dir-show"],
            "size": "20",
            "modifiedTime": "2026-01-01T00:00:00Z"
        })
        .to_string();
        (StatusCode::OK, body)
    }

    async fn handle_changes_list(State(st): State<ReconcileProbeState>) -> impl IntoResponse {
        st.changes_called.store(true, Ordering::SeqCst);
        let coord = st.coord_slot.lock().clone().expect("coordinator seeded");
        let strm_acquired = tokio::time::timeout(
            Duration::from_secs(2),
            coord.lock_for_strm_dirs_cancellable(std::slice::from_ref(&st.out_dir), None),
        )
        .await
        .is_ok_and(|r| r.is_ok());
        st.strm_lock_free.store(strm_acquired, Ordering::SeqCst);
        let drive_lock = coord.lock_for_drive(&st.drive_id);
        let drive_free = drive_lock.try_lock().is_ok();
        st.drive_lock_free.store(drive_free, Ordering::SeqCst);

        let body = serde_json::json!({
            "newStartPageToken": "10",
            "changes": []
        })
        .to_string();
        (StatusCode::OK, body)
    }

    let changes_called = Arc::new(AtomicBool::new(false));
    let strm_lock_free = Arc::new(AtomicBool::new(false));
    let drive_lock_free = Arc::new(AtomicBool::new(false));
    let coord_slot = Arc::new(parking_lot::Mutex::new(None));
    let state = ReconcileProbeState {
        base_url: Arc::new(parking_lot::Mutex::new(String::new())),
        coord_slot: Arc::clone(&coord_slot),
        out_dir: out_dir.clone(),
        drive_id: drive.drive_id.clone(),
        changes_called: Arc::clone(&changes_called),
        strm_lock_free: Arc::clone(&strm_lock_free),
        drive_lock_free: Arc::clone(&drive_lock_free),
    };
    let app = Router::new()
        .route("/upload/drive/v3/files/:id", patch(handle_patch_upload))
        .route("/resumable/session/:id", put(handle_put_session))
        .route("/drive/v3/changes", get(handle_changes_list))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    *state.base_url.lock() = base_url.clone();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.auth().seed_access_token(&acc.id, "tok_ord");
    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );
    *coord_slot.lock() = Some(coord.clone());

    let res = sync_selected_from_cloud(
        &coord,
        &make_meta_upload_sync_req(
            &drive.drive_id,
            &out_dir,
            false,
            MetaConflictPolicy::LocalUpload,
        ),
    )
    .await
    .unwrap();
    srv_handle.abort();

    assert_eq!(res.meta_uploaded, 1);
    assert_eq!(res.failed, 0);
    assert!(
        changes_called.load(Ordering::SeqCst),
        "tokenized drive must reconcile via changes.list after metadata upload"
    );
    assert!(
        strm_lock_free.load(Ordering::SeqCst),
        "strm_dir_locks must be released before reconcile_drive_after_cloud_mutation"
    );
    assert!(
        drive_lock_free.load(Ordering::SeqCst),
        "drive_locks must not be held when calling reconcile_drive_after_cloud_mutation"
    );
    let node = db.get_node("nfo-1").await.unwrap().unwrap();
    assert_eq!(
        node.size, 10,
        "tokenized drive must leave gd_nodes untouched for the reconciler"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_local_organize_selective_flags_nested_empty_dirs_and_symlink_safety() {
    use crate::filemanager::types::FmLocalOrganizeReq;
    use crate::models::FileManagerRoot;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("organize_root");
    let nested_empty = root.join("EmptyOuter").join("EmptyInner");
    let orphan_dir = root.join("OrphanDir");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&nested_empty).unwrap();
    std::fs::create_dir_all(&orphan_dir).unwrap();

    let zero_file = root.join("empty.txt");
    let orphan_nfo = orphan_dir.join("ghost.nfo");
    std::fs::write(&zero_file, b"").unwrap();
    std::fs::write(&orphan_nfo, b"<movie/>").unwrap();

    #[cfg(unix)]
    let zero_symlink = {
        let link = root.join("zero_link.txt");
        std::os::unix::fs::symlink(&zero_file, &link).unwrap();
        link
    };

    let db = Database::open(&data_dir.join("org_flags.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "OrgRoot".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    // Passing a file path instead of a directory must fail.
    let file_err = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: zero_file.to_string_lossy().to_string(),
            dry_run: true,
            clean_empty_dirs: true,
            clean_orphan_metas: true,
            clean_zero_files: true,
        },
    )
    .await
    .unwrap_err();
    assert!(file_err.to_string().contains("不是目录"));

    // All toggles disabled produces zero findings and deletes nothing.
    let noop = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: root.to_string_lossy().to_string(),
            dry_run: false,
            clean_empty_dirs: false,
            clean_orphan_metas: false,
            clean_zero_files: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(noop.zero_files, 0);
    assert_eq!(noop.orphan_metas, 0);
    assert_eq!(noop.empty_dirs, 0);
    assert_eq!(noop.deleted_total, 0);

    // Dry-run cascades bottom-up: EmptyInner -> EmptyOuter and OrphanDir after ghost.nfo.
    let dry = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: root.to_string_lossy().to_string(),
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
    assert_eq!(dry.empty_dirs, 3);
    assert_eq!(dry.deleted_total, 0);
    assert!(zero_file.exists());
    assert!(orphan_nfo.exists());
    assert!(nested_empty.exists());

    // Real execution deletes regular zero-byte file, orphan nfo, and all three empty dirs,
    // while leaving symlinks untouched.
    let real = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: root.to_string_lossy().to_string(),
            dry_run: false,
            clean_empty_dirs: true,
            clean_orphan_metas: true,
            clean_zero_files: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(real.zero_files, 1);
    assert_eq!(real.orphan_metas, 1);
    assert_eq!(real.empty_dirs, 3);
    assert_eq!(real.deleted_total, 5);
    assert!(!zero_file.exists());
    assert!(!orphan_nfo.exists());
    assert!(!root.join("EmptyOuter").exists());
    assert!(!orphan_dir.exists());
    #[cfg(unix)]
    assert!(std::fs::symlink_metadata(&zero_symlink).is_ok());

    coord.shutdown_log_writer().await;
}

#[test]
fn test_apply_sync_overrides_preserves_mount_root_when_blank_and_trims() {
    use super::cloud_sync::resolve_sync_task_and_paths;
    use crate::filemanager::types::FmSyncSelectedReq;
    use crate::models::{
        AppConfig, CloudLinkType, DriveRecord, MetaDownloadSource, StrmMode, SyncTask,
    };

    let drive = DriveRecord {
        drive_id: "drv_ov".into(),
        drive_name: "OvDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".into(),
    };
    let existing_task = SyncTask {
        drive_id: "drv_ov".into(),
        cloud_monitor_path: "/OvDrive".into(),
        local_mount_root: "/mnt/original".into(),
        strm_output_dir: "/tmp/strm".into(),
        ..SyncTask::default()
    };

    let blank_mount_req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
        "drive_id": "drv_ov",
        "item_ids": [],
        "local_mount_root": "   ",
        "strm_mode": "cloud",
        "cloud_link_type": "alist",
        "cloud_base_url": "  https://example.com  ",
        "cloud_url_suffix": "  ?raw=1  ",
        "strm_strip_prefix": "  /OvDrive  ",
        "strm_exts": " .mkv,.mp4 ",
        "min_video_size_mb": 42,
        "exclude_keywords": " sample,trailer ",
        "skip_bdmv_fragments": false,
        "force_overwrite_strm": true,
        "download_missing_meta": false,
        "meta_download_source": "local_mount",
        "meta_exts": " .nfo,.srt ",
        "conflict_policy": "cloud_overwrite",
        "upload_meta_whitelist": " .nfo "
    }))
    .unwrap();

    let (task, _, _) = resolve_sync_task_and_paths(
        &drive,
        &AppConfig::default(),
        Some(existing_task),
        "/OvDrive/Movies/a.mkv",
        &blank_mount_req,
    )
    .unwrap();
    assert_eq!(task.local_mount_root, "/mnt/original");
    assert_eq!(task.strm_mode, StrmMode::Cloud);
    assert_eq!(task.cloud_link_type, CloudLinkType::Alist);
    assert_eq!(task.cloud_base_url, "https://example.com");
    assert_eq!(task.cloud_url_suffix, "?raw=1");
    assert_eq!(task.strm_strip_prefix, "/OvDrive");
    assert_eq!(task.strm_exts, ".mkv,.mp4");
    assert_eq!(task.min_video_size_mb, 42);
    assert_eq!(task.exclude_keywords, "sample,trailer");
    assert!(!task.skip_bdmv_fragments);
    assert!(task.force_overwrite_strm);
    assert!(!task.download_missing_meta);
    assert_eq!(task.meta_download_source, MetaDownloadSource::LocalMount);
    assert_eq!(task.meta_exts, ".nfo,.srt");
    assert_eq!(task.conflict_policy, MetaConflictPolicy::CloudOverwrite);
    assert_eq!(task.upload_meta_whitelist, ".nfo");
}

#[tokio::test]
async fn test_local_organize_rejects_ancestor_of_data_dir() {
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::filemanager::types::FmLocalOrganizeReq;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::FileManagerRoot;

    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("media");
    let nested_data_dir = media_dir.join(".strmflow-data");
    let data_empty_dir = nested_data_dir.join("empty_internal");
    std::fs::create_dir_all(&data_empty_dir).unwrap();
    let data_zero_file = nested_data_dir.join("sentinel.zero");
    std::fs::write(&data_zero_file, b"").unwrap();
    let media_zero_file = media_dir.join("junk.zero");
    std::fs::write(&media_zero_file, b"").unwrap();

    let db = Database::open(&nested_data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();

    // End-to-end organize must refuse a root that is an ancestor of data_dir.
    let err = organize_local_dir(
        &coord,
        &FmLocalOrganizeReq {
            root_path: media_dir.to_string_lossy().to_string(),
            dry_run: false,
            clean_empty_dirs: true,
            clean_orphan_metas: true,
            clean_zero_files: true,
        },
    )
    .await
    .unwrap_err();
    assert!(crate::filemanager::security::is_access_denied_error(
        &err.to_string()
    ));
    assert!(data_zero_file.exists());
    assert!(data_empty_dir.exists());
}

#[tokio::test]
async fn test_fm_sync_selected_rejects_cross_drive_items_and_cancels_on_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("data").join("test.db");
    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();

    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-out".into(),
        name: "Out".into(),
        path: out_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_google_account("acc-iso", true, false);
    db.upsert_account(&acc).await.unwrap();
    let drive_a = DriveRecord {
        drive_id: "drv-a".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DriveA".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let mut drive_b = drive_a.clone();
    drive_b.drive_id = "drv-b".into();
    drive_b.drive_name = "DriveB".into();
    db.upsert_drive(&drive_a).await.unwrap();
    db.upsert_drive(&drive_b).await.unwrap();
    db.upsert_nodes_batch(&[
        CloudNode {
            id: "node-a".into(),
            drive_id: "drv-a".into(),
            parent_id: "drv-a".into(),
            name: "A.mkv".into(),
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
            id: "node-b".into(),
            drive_id: "drv-b".into(),
            parent_id: "drv-b".into(),
            name: "B.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ])
    .await
    .unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx)
    .with_disk_logging_disabled();

    let mut cross_req =
        make_meta_upload_sync_req("drv-a", &out_dir, true, MetaConflictPolicy::KeepLocal);
    cross_req.item_ids = vec!["node-b".into()];
    let cross_err = sync_selected_from_cloud(&coord, &cross_req)
        .await
        .unwrap_err();
    assert!(crate::filemanager::security::is_access_denied_error(
        &cross_err.to_string()
    ));

    shutdown_tx.send(true).unwrap();
    let mut shut_req =
        make_meta_upload_sync_req("drv-a", &out_dir, false, MetaConflictPolicy::KeepLocal);
    shut_req.item_ids = vec!["node-a".into()];
    let shut_err = sync_selected_from_cloud(&coord, &shut_req)
        .await
        .unwrap_err();
    assert!(shut_err.to_string().contains("关闭"));
}
