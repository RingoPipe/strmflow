use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use uuid::Uuid;

#[test]
fn test_staged_overlay_atomic_commit_and_rename_sibling_protection() {
    let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_test_{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let db = Database::open(&tmp_dir.join("ov.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "gdshare".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_old".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let bdb = db.blocking();
    bdb.upsert_drive(&drive).unwrap();
    let initial_nodes = vec![
        CloudNode {
            id: "dir_anime".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "Anime".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dup_a".into(),
            drive_id: "drv1".into(),
            parent_id: "dir_anime".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1000,
            md5_checksum: "md5a".into(),
            modified_time: 2,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dup_b".into(),
            drive_id: "drv1".into(),
            parent_id: "dir_anime".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1000,
            md5_checksum: "md5b".into(),
            modified_time: 3,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "del_me".into(),
            drive_id: "drv1".into(),
            parent_id: "dir_anime".into(),
            name: "E02.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 900,
            md5_checksum: "md5c".into(),
            modified_time: 4,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    bdb.replace_drive_tree(&drive, &initial_nodes).unwrap();

    // Stage rename of dup_a -> E01_alt.mkv and delete of del_me in overlay ONLY (DB untouched yet!)
    let mut overlay = StagedTreeOverlay::default();
    let mut renamed_a = initial_nodes[1].clone();
    renamed_a.name = "E01_alt.mkv".into();
    overlay.upsert(renamed_a);
    overlay.mark_deleted_file("del_me".into());

    // Before commit, SQLite still holds pre-batch state & old token (crash-safe!)
    assert_eq!(
        bdb.resolve_node_path("dup_a").unwrap().as_deref(),
        Some("/gdshare/Anime/E01.mkv")
    );
    assert!(bdb.get_node("del_me").unwrap().is_some());
    assert_eq!(
        bdb.get_drive("drv1").unwrap().unwrap().start_page_token,
        "tok_old"
    );

    // Overlay sees post-mutation paths AND detects surviving sibling dup_b for dup_a's old name
    assert_eq!(
        overlay.resolve_node_path(&bdb, "dup_a").unwrap().as_deref(),
        Some("/gdshare/Anime/E01_alt.mkv")
    );
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_anime", "E01.mkv", "dup_a")
        .unwrap());
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_anime", "E02.mkv", "del_me")
        .unwrap());

    // Atomic single-transaction commit advances tree AND token together
    let ordered = overlay.ordered_upserts();
    bdb.commit_incremental_batch(
        "drv1",
        &ordered,
        &overlay.deleted_dir_ids,
        &overlay.deleted_file_ids,
        Some("tok_new"),
    )
    .unwrap();
    assert_eq!(
        bdb.resolve_node_path("dup_a").unwrap().as_deref(),
        Some("/gdshare/Anime/E01_alt.mkv")
    );
    assert!(bdb.get_node("del_me").unwrap().is_none());
    assert_eq!(
        bdb.get_drive("drv1").unwrap().unwrap().start_page_token,
        "tok_new"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_apply_snapshot_isolates_from_concurrent_replace_drive_tree() {
    let tmp_dir = std::env::temp_dir().join(format!("sf_inc_snap_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(strm_dir.join("Anime")).unwrap();
    let dup_strm = strm_dir.join("Anime").join("E01.strm");
    std::fs::write(&dup_strm, "/mnt/Drive/Anime/E01.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = make_test_sa_account_with_token_uri("sa_snap", String::new());
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_snap".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Drive".into(),
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_10".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 6,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    let nodes = vec![
        CloudNode {
            id: "drv_snap".into(),
            drive_id: "drv_snap".into(),
            parent_id: String::new(),
            name: "Drive".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dir_anime".into(),
            drive_id: "drv_snap".into(),
            parent_id: "drv_snap".into(),
            name: "Anime".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dup_a".into(),
            drive_id: "drv_snap".into(),
            parent_id: "dir_anime".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 500 * 1024 * 1024,
            md5_checksum: "md5a".into(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dup_b".into(),
            drive_id: "drv_snap".into(),
            parent_id: "dir_anime".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 500 * 1024 * 1024,
            md5_checksum: "md5b".into(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dir_moved".into(),
            drive_id: "drv_snap".into(),
            parent_id: "dir_anime".into(),
            name: "Season2".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "moved_ep".into(),
            drive_id: "drv_snap".into(),
            parent_id: "dir_moved".into(),
            name: "E02.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 500 * 1024 * 1024,
            md5_checksum: "md5e2".into(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let task = SyncTask {
        id: "t_snap".into(),
        name: "SnapTask".into(),
        enabled: true,
        drive_id: "drv_snap".into(),
        cloud_monitor_path: "Drive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt/Drive".into(),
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
        min_video_size_mb: 1,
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

    let mut overlay = StagedTreeOverlay::default();
    overlay.mark_deleted_file("dup_a".into());
    let changes = vec![
        ResolvedCloudChange {
            file_id: "dup_a".into(),
            is_dir: false,
            old_path: Some("/Drive/Anime/E01.mkv".into()),
            new_path: None,
            old_parent_id: "dir_anime".into(),
            old_name: "E01.mkv".into(),
            old_md5: "md5a".into(),
            old_size: 500 * 1024 * 1024,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "dir_moved".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/Drive/Anime/Season2".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(nodes[4].clone()),
            deleted_subtree_files: 0,
        },
    ];

    // Pre-snapshot under `drive_locks`, then clobber `gd_nodes` (simulating a concurrent
    // `pull_drive_full_tree_two_phase` after `drive_locks` is released).
    let changes_for_snap = changes.clone();
    let apply_snapshot = db
        .run_blocking(move |bdb| {
            Ok(SyncCoordinator::build_incremental_apply_snapshot(
                &bdb,
                "drv_snap",
                &changes_for_snap,
                &overlay,
            ))
        })
        .await
        .unwrap();
    db.replace_drive_tree(&drive, &[]).await.unwrap();
    assert_eq!(db.list_all_drive_nodes("drv_snap").await.unwrap().len(), 1);

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let mut cached_read_pool = None;
    let (stats, _, _, _) = coord
        .apply_changes_to_task_with_pool_snapshot(
            &task,
            &acc,
            &drive,
            &changes,
            &apply_snapshot,
            &AppConfig::default(),
            "RealtimeWebhook",
            false,
            &mut cached_read_pool,
            None,
            None,
        )
        .await
        .unwrap();

    assert_eq!(
        stats.duplicate_siblings_spared, 1,
        "surviving sibling protection must come from pre-snapshot, not clobbered gd_nodes"
    );
    assert!(
        dup_strm.exists(),
        "E01.strm must be spared because dup_b was snapshotted before gd_nodes replacement"
    );
    assert_eq!(
        stats.strm_created, 1,
        "moved directory descendant STRM must come from pre-snapshot, not clobbered gd_nodes"
    );
    assert!(strm_dir
        .join("Anime")
        .join("Season2")
        .join("E02.strm")
        .exists());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_staged_overlay_secondary_index_surviving_sibling_parity() {
    let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_idx_{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let db = Database::open(&tmp_dir.join("ov_idx.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "gd".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let bdb = db.blocking();
    bdb.upsert_drive(&drive).unwrap();
    let make_node =
        |id: &str, parent_id: &str, name: &str, is_dir: bool, trashed: bool| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: 100,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed,
        };
    bdb.replace_drive_tree(
        &drive,
        &[
            make_node("dir_a", "drv1", "DirA", true, false),
            make_node("dir_b", "drv1", "DirB", true, false),
            make_node("db_orig", "dir_a", "E01.mkv", false, false),
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    // 1. Upsert a new sibling in dir_a with same name E01.mkv
    overlay.upsert(make_node("ov_sib", "dir_a", "E01.mkv", false, false));
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "E01.mkv", "db_orig")
        .unwrap());
    // Different drive/parent/name must not match
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv_other", "dir_a", "E01.mkv", "db_orig")
        .unwrap());
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_b", "E01.mkv", "db_orig")
        .unwrap());

    // 2. Rename ov_sib -> E02.mkv: old (dir_a, E01.mkv) must no longer match via overlay
    overlay.upsert(make_node("ov_sib", "dir_a", "E02.mkv", false, false));
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "E01.mkv", "db_orig")
        .unwrap());
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "E02.mkv", "other")
        .unwrap());

    // 3. Move ov_sib to dir_b: old (dir_a, E02.mkv) removed, new (dir_b, E02.mkv) present
    overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, false));
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "E02.mkv", "other")
        .unwrap());
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
        .unwrap());

    // 4. Mark ov_sib as trashed via upsert: must no longer count as surviving sibling
    overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, true));
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
        .unwrap());

    // 5. Upsert alive again, then mark_deleted_file
    overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, false));
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
        .unwrap());
    overlay.mark_deleted_file("ov_sib".into());
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
        .unwrap());

    // 6. Directory upsert + mark_deleted_dir
    overlay.upsert(make_node("sub_dir", "dir_a", "Season 1", true, false));
    assert!(overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "Season 1", "other_dir")
        .unwrap());
    overlay.mark_deleted_dir("sub_dir".into());
    assert!(!overlay
        .find_surviving_sibling(&bdb, "drv1", "dir_a", "Season 1", "other_dir")
        .unwrap());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_staged_overlay_path_memoization_backfill_and_delete_invalidation() {
    let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_memo_{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let db = Database::open(&tmp_dir.join("ov_memo.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "gd".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let bdb = db.blocking();
    bdb.upsert_drive(&drive).unwrap();
    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    bdb.replace_drive_tree(&drive, &[make_node("dir_a", "drv1", "DirA", true)])
        .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(make_node("file_1", "dir_a", "file1.mkv", false));
    overlay.upsert(make_node("file_orphan", "dir_missing", "orphan.mkv", false));

    let ids = vec![
        Some("file_1".to_string()),
        Some("file_orphan".to_string()),
        None,
    ];
    let initial = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
    assert_eq!(
        initial,
        vec![Some("/gd/DirA/file1.mkv".to_string()), None, None]
    );
    assert_eq!(
        overlay.resolved_paths.get("file_1"),
        Some(&Some("/gd/DirA/file1.mkv".to_string()))
    );
    assert_eq!(overlay.resolved_paths.get("file_orphan"), Some(&None));

    // Backfill missing ancestor: preserves Some entries while clearing None orphan entries
    overlay.upsert_backfilled_ancestor(make_node("dir_missing", "drv1", "MissingDir", true));
    assert_eq!(
        overlay.resolved_paths.get("file_1"),
        Some(&Some("/gd/DirA/file1.mkv".to_string())),
        "already-resolved Some paths must stay cached across backfill"
    );
    assert!(
        !overlay.resolved_paths.contains_key("file_orphan"),
        "previously unresolved None orphan entries must be invalidated on backfill"
    );

    let after_backfill = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
    assert_eq!(
        after_backfill,
        vec![
            Some("/gd/DirA/file1.mkv".to_string()),
            Some("/gd/MissingDir/orphan.mkv".to_string()),
            None
        ]
    );

    // Deleting dir_a invalidates file_1 while preserving file_orphan
    overlay.mark_deleted_dir("dir_a".into());
    let after_delete = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
    assert_eq!(
        after_delete,
        vec![None, Some("/gd/MissingDir/orphan.mkv".to_string()), None]
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
