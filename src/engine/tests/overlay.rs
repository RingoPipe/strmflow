use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;

#[test]
fn test_staged_overlay_atomic_commit_and_rename_sibling_protection() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        &crate::db::IncrementalCommitSideEffects::default(),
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_apply_snapshot_isolates_from_concurrent_replace_drive_tree() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &AppConfig::default(),
                mode_label: "RealtimeWebhook",
                dry_run: false,
            },
            &apply_snapshot,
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
}

#[test]
fn test_staged_overlay_secondary_index_surviving_sibling_parity() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
}

#[test]
fn test_staged_overlay_path_memoization_backfill_and_delete_invalidation() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
    bdb.replace_drive_tree(
        &drive,
        &[
            make_node("dir_a", "drv1", "DirA", true),
            make_node("dir_a_sub", "dir_a", "Sub", true),
            make_node("dir_dup_1", "drv1", "DupName", true),
            make_node("dir_dup_2", "drv1", "DupName", true),
            make_node("dir_uncached", "drv1", "Uncached", true),
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(make_node("file_1", "dir_a", "file1.mkv", false));
    overlay.upsert(make_node("file_1_deep", "dir_a_sub", "deep.mkv", false));
    overlay.upsert(make_node("file_dup_1", "dir_dup_1", "ep1.mkv", false));
    overlay.upsert(make_node("file_dup_2", "dir_dup_2", "ep2.mkv", false));
    overlay.upsert(make_node("file_orphan", "dir_missing", "orphan.mkv", false));

    let ids = vec![
        Some("file_1".to_string()),
        Some("file_1_deep".to_string()),
        Some("file_dup_1".to_string()),
        Some("file_dup_2".to_string()),
        Some("file_orphan".to_string()),
        None,
    ];
    let initial = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
    assert_eq!(
        initial,
        vec![
            Some("/gd/DirA/file1.mkv".to_string()),
            Some("/gd/DirA/Sub/deep.mkv".to_string()),
            Some("/gd/DupName/ep1.mkv".to_string()),
            Some("/gd/DupName/ep2.mkv".to_string()),
            None,
            None,
        ]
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
            Some("/gd/DirA/Sub/deep.mkv".to_string()),
            Some("/gd/DupName/ep1.mkv".to_string()),
            Some("/gd/DupName/ep2.mkv".to_string()),
            Some("/gd/MissingDir/orphan.mkv".to_string()),
            None,
        ]
    );

    // Deleting an uncached directory must preserve existing resolved_paths entries
    let cached_before_uncached_delete = overlay.resolved_paths.len();
    overlay.mark_deleted_dir("dir_uncached".into());
    assert_eq!(
        overlay.resolved_paths.len(),
        cached_before_uncached_delete,
        "deleting an uncached directory must not wipe resolved_paths"
    );
    assert_eq!(
        overlay.resolved_paths.get("file_1"),
        Some(&Some("/gd/DirA/file1.mkv".to_string()))
    );

    // Deleting dir_dup_1 must evict only dir_dup_1 and its descendants, preserving same-name sibling dir_dup_2
    overlay.mark_deleted_dir("dir_dup_1".into());
    assert!(!overlay.resolved_paths.contains_key("dir_dup_1"));
    assert!(!overlay.resolved_paths.contains_key("file_dup_1"));
    assert_eq!(
        overlay.resolved_paths.get("dir_dup_2"),
        Some(&Some("/gd/DupName".to_string())),
        "same-name sibling folder must remain cached"
    );
    assert_eq!(
        overlay.resolved_paths.get("file_dup_2"),
        Some(&Some("/gd/DupName/ep2.mkv".to_string())),
        "descendant of same-name sibling folder must remain cached"
    );

    // Deleting dir_a invalidates file_1 and nested file_1_deep while preserving file_orphan and file_dup_2
    overlay.mark_deleted_dir("dir_a".into());
    assert!(!overlay.resolved_paths.contains_key("dir_a"));
    assert!(!overlay.resolved_paths.contains_key("dir_a_sub"));
    assert!(!overlay.resolved_paths.contains_key("file_1"));
    assert!(!overlay.resolved_paths.contains_key("file_1_deep"));
    assert_eq!(
        overlay.resolved_paths.get("file_orphan"),
        Some(&Some("/gd/MissingDir/orphan.mkv".to_string()))
    );

    let after_delete = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
    assert_eq!(
        after_delete,
        vec![
            None,
            None,
            None,
            Some("/gd/DupName/ep2.mkv".to_string()),
            Some("/gd/MissingDir/orphan.mkv".to_string()),
            None,
        ]
    );
}

#[test]
fn test_staged_overlay_list_subtree_nested_moves_trashed_and_cycles() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let _ = std::fs::create_dir_all(&tmp_dir);
    let db = Database::open(&tmp_dir.join("ov_subtree.db")).unwrap();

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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
            make_node("root_dir", "drv1", "Root", true, false),
            make_node("nested_d1", "root_dir", "D1", true, false),
            make_node("nested_d2", "nested_d1", "D2", true, false),
            make_node("nested_file", "nested_d2", "ep1.mkv", false, false),
            make_node("db_trashed_file", "nested_d1", "db_trash.mkv", false, true),
            make_node("ov_trashed_file", "nested_d1", "ov_trash.mkv", false, false),
            make_node("dir_moved_out", "root_dir", "MovedOut", true, false),
            make_node("file_moved_out", "dir_moved_out", "gone.mkv", false, false),
            make_node("dir_deleted", "root_dir", "DeletedDir", true, false),
            make_node("file_under_deleted", "dir_deleted", "del.mkv", false, false),
            make_node("file_deleted", "root_dir", "del_file.mkv", false, false),
            make_node("outside_sink", "drv1", "Sink", true, false),
            make_node("outside_dir", "drv1", "MovedIn", true, false),
            make_node("outside_sub", "outside_dir", "Sub", true, false),
            make_node("outside_leaf", "outside_sub", "in1.mkv", false, false),
            make_node("outside_dir2", "drv1", "MovedIn2", true, false),
            make_node("outside_leaf2", "outside_dir2", "in2.mkv", false, false),
            make_node("cyc_a", "root_dir", "CycA", true, false),
            make_node("cyc_b", "cyc_a", "CycB", true, false),
            make_node("cyc_file", "cyc_b", "cyc.mkv", false, false),
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    // Move outside_dir into nested_d1 and outside_dir2 into outside_sub to verify batched multi-hop discovery
    overlay.upsert(make_node(
        "outside_dir",
        "nested_d1",
        "MovedIn",
        true,
        false,
    ));
    overlay.upsert(make_node(
        "outside_dir2",
        "outside_sub",
        "MovedIn2",
        true,
        false,
    ));
    // Move dir_moved_out outside root_dir
    overlay.upsert(make_node(
        "dir_moved_out",
        "outside_sink",
        "MovedOut",
        true,
        false,
    ));
    // Trash ov_trashed_file and delete dir_deleted and file_deleted in overlay
    overlay.upsert(make_node(
        "ov_trashed_file",
        "nested_d1",
        "ov_trash.mkv",
        false,
        true,
    ));
    overlay.mark_deleted_dir("dir_deleted".into());
    overlay.mark_deleted_file("file_deleted".into());
    // Introduce a reachable cycle root_dir -> cyc_a -> cyc_b -> root_dir in overlay
    overlay.upsert(make_node("root_dir", "cyc_b", "Root", true, false));

    let items = overlay
        .list_subtree_files_with_rel_path(&bdb, "drv1", "root_dir")
        .unwrap();
    let files_by_id: std::collections::HashMap<String, String> = items
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, rel)| (n.id.clone(), rel.clone()))
        .collect();

    assert_eq!(
        files_by_id.get("nested_file").map(String::as_str),
        Some("D1/D2/ep1.mkv")
    );
    assert_eq!(
        files_by_id.get("outside_leaf").map(String::as_str),
        Some("D1/MovedIn/Sub/in1.mkv")
    );
    assert_eq!(
        files_by_id.get("outside_leaf2").map(String::as_str),
        Some("D1/MovedIn/Sub/MovedIn2/in2.mkv")
    );
    assert_eq!(
        files_by_id.get("cyc_file").map(String::as_str),
        Some("CycA/CycB/cyc.mkv")
    );
    assert!(!files_by_id.contains_key("db_trashed_file"));
    assert!(!files_by_id.contains_key("ov_trashed_file"));
    assert!(!files_by_id.contains_key("file_moved_out"));
    assert!(!files_by_id.contains_key("file_under_deleted"));
    assert!(!files_by_id.contains_key("file_deleted"));
    assert_eq!(files_by_id.len(), 4);
}

#[test]
fn test_staged_overlay_upserted_by_parent_index_and_folder_lookup() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("ov_parent_idx.db")).unwrap();
    let bdb = db.blocking();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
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
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();

    // Upsert child folder under dir_a
    overlay.upsert(make_node("sub1", "dir_a", "SubOld", true, false));
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_a".into()))
        .is_some_and(|s| s.contains("sub1")));
    assert_eq!(
        overlay
            .find_folder_id_by_path(&bdb, "drv1", "/gd/DirA/SubOld")
            .unwrap()
            .as_deref(),
        Some("sub1")
    );

    // Rename in same parent keeps sub1 indexed under dir_a and updates path lookup
    overlay.upsert(make_node("sub1", "dir_a", "SubNew", true, false));
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_a".into()))
        .is_some_and(|s| s.contains("sub1")));
    assert_eq!(
        overlay
            .find_folder_id_by_path(&bdb, "drv1", "/gd/DirA/SubOld")
            .unwrap(),
        None
    );
    assert_eq!(
        overlay
            .find_folder_id_by_path(&bdb, "drv1", "/gd/DirA/SubNew")
            .unwrap()
            .as_deref(),
        Some("sub1")
    );

    // Move sub1 from dir_a to dir_b removes old parent bucket and populates new parent bucket
    overlay.upsert(make_node("sub1", "dir_b", "SubNew", true, false));
    assert!(!overlay
        .upserted_by_parent
        .contains_key(&("drv1".into(), "dir_a".into())));
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_b".into()))
        .is_some_and(|s| s.contains("sub1")));
    assert_eq!(
        overlay
            .find_folder_id_by_path(&bdb, "drv1", "/gd/DirB/SubNew")
            .unwrap()
            .as_deref(),
        Some("sub1")
    );

    // Trashing removes sub1 from upserted_by_parent; un-trashing restores it
    overlay.upsert(make_node("sub1", "dir_b", "SubNew", true, true));
    assert!(!overlay
        .upserted_by_parent
        .contains_key(&("drv1".into(), "dir_b".into())));
    assert_eq!(
        overlay
            .find_folder_id_by_path(&bdb, "drv1", "/gd/DirB/SubNew")
            .unwrap(),
        None
    );
    overlay.upsert(make_node("sub1", "dir_b", "SubNew", true, false));
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_b".into()))
        .is_some_and(|s| s.contains("sub1")));

    // Deleting file and directory removes them from upserted_by_parent
    overlay.upsert(make_node("ep1", "dir_b", "E01.mkv", false, false));
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_b".into()))
        .is_some_and(|s| s.contains("ep1") && s.contains("sub1")));
    overlay.mark_deleted_file("ep1".into());
    assert!(overlay
        .upserted_by_parent
        .get(&("drv1".into(), "dir_b".into()))
        .is_some_and(|s| !s.contains("ep1") && s.contains("sub1")));
    overlay.mark_deleted_dir("sub1".into());
    assert!(!overlay
        .upserted_by_parent
        .contains_key(&("drv1".into(), "dir_b".into())));
}

#[test]
fn test_staged_overlay_backfill_targeted_invalidation_and_cached_ancestor_walk() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("ov_bf_cache.db")).unwrap();
    let bdb = db.blocking();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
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
    bdb.replace_drive_tree(&drive, &[make_node("dir_ok", "drv1", "OkDir", true)])
        .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(make_node("file_ok", "dir_ok", "ok.mkv", false));
    overlay.upsert(make_node("file_orphan", "dir_missing", "orphan.mkv", false));

    let paths = overlay
        .resolve_node_paths_batch_cached(
            &bdb,
            &[Some("file_ok".into()), Some("file_orphan".into())],
        )
        .unwrap();
    assert_eq!(paths, vec![Some("/gd/OkDir/ok.mkv".into()), None]);
    assert!(overlay.unresolved_path_ids.contains("file_orphan"));
    assert!(overlay.unresolved_path_ids.contains("dir_missing"));
    assert!(!overlay.unresolved_path_ids.contains("file_ok"));
    assert!(!overlay.unresolved_path_ids.contains("dir_ok"));

    // find_first_missing_ancestor must short-circuit immediately on resolved_paths
    let failed = std::collections::HashSet::new();
    let (missing_for_ok, hops_for_ok) = overlay
        .find_first_missing_ancestor(&bdb, "drv1", "dir_ok", 32, &failed)
        .unwrap();
    assert_eq!(missing_for_ok, None);
    assert_eq!(
        hops_for_ok, 0,
        "cached resolved ancestor must return immediately without walking SQLite"
    );

    // Backfill invalidates only unresolved entries and leaves resolved Some entries intact
    overlay.upsert_backfilled_ancestor(make_node("dir_missing", "drv1", "Recovered", true));
    assert!(overlay.unresolved_path_ids.is_empty());
    assert_eq!(
        overlay.resolved_paths.get("file_ok"),
        Some(&Some("/gd/OkDir/ok.mkv".into()))
    );
    assert_eq!(
        overlay.resolved_paths.get("dir_ok"),
        Some(&Some("/gd/OkDir".into()))
    );
    assert!(!overlay.resolved_paths.contains_key("file_orphan"));
    assert!(!overlay.resolved_paths.contains_key("dir_missing"));
    assert_eq!(
        overlay
            .resolve_node_path_cached(&bdb, "file_orphan")
            .unwrap()
            .as_deref(),
        Some("/gd/Recovered/orphan.mkv")
    );
}

#[test]
fn test_incremental_apply_snapshot_nested_dir_pruning_respects_monitor_prefixes() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("ov_prune.db")).unwrap();
    let bdb = db.blocking();
    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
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
    let dir_anime = make_node("dir_anime", "drv1", "Anime", true);
    let dir_s2 = make_node("dir_s2", "dir_anime", "Season2", true);
    bdb.replace_drive_tree(
        &drive,
        &[
            dir_anime.clone(),
            dir_s2.clone(),
            make_node("ep1", "dir_anime", "E01.mkv", false),
            make_node("ep2", "dir_s2", "E02.mkv", false),
        ],
    )
    .unwrap();

    let changes = vec![
        ResolvedCloudChange {
            file_id: "dir_s2".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/Drive/Anime/Season2".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(dir_s2),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "dir_anime".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/Drive/Anime".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(dir_anime),
            deleted_subtree_files: 0,
        },
    ];

    // When monitor prefix covers the ancestor, nested child dir_s2 is pruned to avoid duplicate subtrees
    let mut overlay_pruned = StagedTreeOverlay::default();
    let root_prefixes = vec!["/Drive".to_string()];
    let snap_pruned = SyncCoordinator::build_incremental_apply_snapshot_with_prefixes(
        &bdb,
        "drv1",
        &changes,
        &mut overlay_pruned,
        Some(&root_prefixes),
    );
    assert!(snap_pruned.dir_subtrees.contains_key("dir_anime"));
    assert!(
        !snap_pruned.dir_subtrees.contains_key("dir_s2"),
        "nested dir_s2 should be pruned when no monitor prefix starts strictly inside /Drive/Anime"
    );
    let anime_files: std::collections::HashSet<&str> = snap_pruned.dir_subtrees["dir_anime"]
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, _)| n.id.as_str())
        .collect();
    assert!(anime_files.contains("ep1"));
    assert!(anime_files.contains("ep2"));

    // When a task monitor prefix starts at the nested child directory, dir_s2 must be retained
    let mut overlay_retained = StagedTreeOverlay::default();
    let nested_prefixes = vec!["/Drive/Anime/Season2".to_string()];
    let snap_retained = SyncCoordinator::build_incremental_apply_snapshot_with_prefixes(
        &bdb,
        "drv1",
        &changes,
        &mut overlay_retained,
        Some(&nested_prefixes),
    );
    assert!(snap_retained.dir_subtrees.contains_key("dir_anime"));
    assert!(
        snap_retained.dir_subtrees.contains_key("dir_s2"),
        "nested dir_s2 must be retained when a task monitor prefix starts at /Drive/Anime/Season2"
    );
    let s2_files: std::collections::HashMap<&str, &str> = snap_retained.dir_subtrees["dir_s2"]
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, rel)| (n.id.as_str(), rel.as_str()))
        .collect();
    assert_eq!(s2_files.get("ep2").copied(), Some("E02.mkv"));
    let anime_files_retained: std::collections::HashSet<&str> = snap_retained.dir_subtrees
        ["dir_anime"]
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, _)| n.id.as_str())
        .collect();
    assert!(anime_files_retained.contains("ep1"));
    assert!(anime_files_retained.contains("ep2"));
}

#[test]
fn test_staged_overlay_batched_surviving_siblings_matches_single_node_semantics() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("ov_batch_sib.db")).unwrap();
    let bdb = db.blocking();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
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
            make_node("dir_live", "drv1", "Live", true, false),
            make_node("dir_dead", "drv1", "Dead", true, false),
            make_node("db_sib_a", "dir_live", "dup.mkv", false, false),
            make_node("db_sib_b", "dir_live", "dup.mkv", false, false),
            make_node("db_only", "dir_live", "solo.mkv", false, false),
            make_node("db_moved_a", "dir_live", "moved.mkv", false, false),
            make_node("db_moved_b", "dir_live", "moved.mkv", false, false),
            make_node("dead_a", "dir_dead", "ghost.mkv", false, false),
            make_node("dead_b", "dir_dead", "ghost.mkv", false, false),
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    // Overlay-upserted surviving sibling for solo.mkv
    overlay.upsert(make_node(
        "ov_new_solo",
        "dir_live",
        "solo.mkv",
        false,
        false,
    ));
    // Rename db_moved_b away so db_moved_a has no surviving sibling at moved.mkv
    overlay.upsert(make_node(
        "db_moved_b",
        "dir_live",
        "moved_elsewhere.mkv",
        false,
        false,
    ));
    // Delete dir_dead so dead_b cannot count as a surviving sibling for dead_a
    overlay.mark_deleted_dir("dir_dead".into());

    let queries: Vec<(String, String, String)> = vec![
        ("dir_live".into(), "solo.mkv".into(), "db_only".into()),
        ("dir_live".into(), "dup.mkv".into(), "db_sib_a".into()),
        ("dir_live".into(), "moved.mkv".into(), "db_moved_a".into()),
        ("dir_dead".into(), "ghost.mkv".into(), "dead_a".into()),
        (String::new(), "empty_parent.mkv".into(), "x".into()),
        ("dir_live".into(), String::new(), "x".into()),
    ];

    let expected: std::collections::HashMap<(String, String, String), bool> = queries
        .iter()
        .map(|(p, n, ex)| {
            let v = overlay
                .find_surviving_sibling(&bdb, "drv1", p, n, ex)
                .unwrap();
            ((p.clone(), n.clone(), ex.clone()), v)
        })
        .collect();

    let batched = overlay
        .find_surviving_siblings_batch(&bdb, "drv1", &queries)
        .unwrap();

    assert_eq!(batched, expected);
    assert_eq!(
        batched.get(&("dir_live".into(), "solo.mkv".into(), "db_only".into())),
        Some(&true)
    );
    assert_eq!(
        batched.get(&("dir_live".into(), "dup.mkv".into(), "db_sib_a".into())),
        Some(&true)
    );
    assert_eq!(
        batched.get(&("dir_live".into(), "moved.mkv".into(), "db_moved_a".into())),
        Some(&false)
    );
    assert_eq!(
        batched.get(&("dir_dead".into(), "ghost.mkv".into(), "dead_a".into())),
        Some(&false)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_backfill_missing_ancestors_deduplicates_shared_missing_parent() {
    use axum::extract::{Path as AxumPath, State};
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::{Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct BackfillMockState {
        parent_fetches: Arc<AtomicUsize>,
        grandparent_fetches: Arc<AtomicUsize>,
    }

    let state = BackfillMockState::default();
    let app = Router::new()
        .route(
            "/drive/v3/files/:file_id",
            get(
                |State(st): State<BackfillMockState>, AxumPath(file_id): AxumPath<String>| async move {
                    match file_id.as_str() {
                        "missing_parent" => {
                            st.parent_fetches.fetch_add(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": "missing_parent",
                                    "driveId": "drv_bf",
                                    "name": "Season1",
                                    "parents": ["missing_grandparent"],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "trashed": false
                                })),
                            )
                        }
                        "missing_grandparent" => {
                            st.grandparent_fetches.fetch_add(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": "missing_grandparent",
                                    "driveId": "drv_bf",
                                    "name": "ShowA",
                                    "parents": ["drv_bf"],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "trashed": false
                                })),
                            )
                        }
                        _ => (
                            StatusCode::NOT_FOUND,
                            Json(serde_json::json!({ "error": { "code": 404 } })),
                        ),
                    }
                },
            ),
        )
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _srv_guard = AbortOnDrop(srv_handle);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("bf_dedup.db")).unwrap();
    let acc = make_test_sa_account_with_token_uri("acc_bf", String::new());
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_bf".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DriveBF".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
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
    db.replace_drive_tree(&drive, &[]).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.seed_test_access_token(&acc.id, "test-bf-token");
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let staged_alive: Vec<crate::engine::incremental::StagedChange> = (1..=5)
        .map(|i| {
            let fid = format!("orphan_ep_{}", i);
            let node = CloudNode {
                id: fid.clone(),
                drive_id: "drv_bf".into(),
                parent_id: "missing_parent".into(),
                name: format!("E0{}.mkv", i),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            };
            crate::engine::incremental::StagedChange {
                entry: crate::gdrive::DriveChangeEntry {
                    file_id: fid,
                    removed_or_trashed: false,
                    node: Some(node),
                },
                is_dir: false,
                old_path: None,
                old_parent_id: String::new(),
                old_name: String::new(),
                old_md5: String::new(),
                old_size: 0,
            }
        })
        .collect();

    let (mut overlay, node_ids) = coord
        .backfill_missing_ancestors(&drive, &acc, &staged_alive, true, None)
        .await
        .unwrap();

    assert_eq!(
        state.parent_fetches.load(Ordering::SeqCst),
        1,
        "shared missing parent must be fetched exactly once across all sibling orphans"
    );
    assert_eq!(
        state.grandparent_fetches.load(Ordering::SeqCst),
        1,
        "shared missing grandparent must be fetched exactly once across all sibling orphans"
    );

    let bdb = db.blocking();
    let resolved = overlay
        .resolve_node_paths_batch_cached(&bdb, &node_ids)
        .unwrap();
    assert_eq!(
        resolved,
        vec![
            Some("/DriveBF/ShowA/Season1/E01.mkv".into()),
            Some("/DriveBF/ShowA/Season1/E02.mkv".into()),
            Some("/DriveBF/ShowA/Season1/E03.mkv".into()),
            Some("/DriveBF/ShowA/Season1/E04.mkv".into()),
            Some("/DriveBF/ShowA/Season1/E05.mkv".into()),
        ]
    );
}

#[test]
fn test_incremental_apply_snapshot_duplicate_sibling_folder_does_not_prune_unrelated_child() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("ov_dup_sibling_prune.db")).unwrap();
    let bdb = db.blocking();
    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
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

    // Two distinct sibling folders both named "Anime" under /Drive
    let dir_anime_1 = make_node("dir_anime_1", "drv1", "Anime", true);
    let dir_anime_2 = make_node("dir_anime_2", "drv1", "Anime", true);
    let dir_s2 = make_node("dir_s2", "dir_anime_2", "Season2", true);
    bdb.replace_drive_tree(
        &drive,
        &[
            dir_anime_2.clone(),
            make_node("ep_in_anime_1", "dir_anime_1", "E01.mkv", false),
            make_node("ep_in_s2", "dir_s2", "E02.mkv", false),
        ],
    )
    .unwrap();

    // Stage dir_anime_1 created/moved at /Drive/Anime and dir_s2 moved into dir_anime_2
    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(dir_anime_1.clone());
    overlay.upsert(dir_s2.clone());

    let changes = vec![
        ResolvedCloudChange {
            file_id: "dir_anime_1".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/Drive/Anime".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(dir_anime_1),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "dir_s2".into(),
            is_dir: true,
            old_path: Some("/Drive/Inbox/Season2".into()),
            new_path: Some("/Drive/Anime/Season2".into()),
            old_parent_id: "dir_inbox".into(),
            old_name: "Season2".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(dir_s2),
            deleted_subtree_files: 0,
        },
    ];

    let root_prefixes = vec!["/Drive".to_string()];
    let snapshot = SyncCoordinator::build_incremental_apply_snapshot_with_prefixes(
        &bdb,
        "drv1",
        &changes,
        &mut overlay,
        Some(&root_prefixes),
    );

    assert!(snapshot.dir_subtrees.contains_key("dir_anime_1"));
    assert!(
        snapshot.dir_subtrees.contains_key("dir_s2"),
        "dir_s2 under dir_anime_2 must NOT be pruned by same-named sibling dir_anime_1"
    );
    let s2_files: std::collections::HashMap<&str, &str> = snapshot.dir_subtrees["dir_s2"]
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, rel)| (n.id.as_str(), rel.as_str()))
        .collect();
    assert_eq!(s2_files.get("ep_in_s2").copied(), Some("E02.mkv"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_backfill_missing_ancestors_does_not_skip_parent_after_hop_budget_exhaustion() {
    use axum::extract::{Path as AxumPath, State};
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::{Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct HopBudgetMockState {
        deep_missing_fetches: Arc<AtomicUsize>,
        top_missing_fetches: Arc<AtomicUsize>,
    }

    let state = HopBudgetMockState::default();
    let app = Router::new()
        .route(
            "/drive/v3/files/:file_id",
            get(
                |State(st): State<HopBudgetMockState>, AxumPath(file_id): AxumPath<String>| async move {
                    match file_id.as_str() {
                        "missing_low" => {
                            st.deep_missing_fetches.fetch_add(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": "missing_low",
                                    "driveId": "drv_hop",
                                    "name": "LowDir",
                                    "parents": ["chain_0"],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "trashed": false
                                })),
                            )
                        }
                        "missing_top" => {
                            st.top_missing_fetches.fetch_add(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": "missing_top",
                                    "driveId": "drv_hop",
                                    "name": "TopDir",
                                    "parents": ["drv_hop"],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "trashed": false
                                })),
                            )
                        }
                        _ => (
                            StatusCode::NOT_FOUND,
                            Json(serde_json::json!({ "error": { "code": 404 } })),
                        ),
                    }
                },
            ),
        )
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _srv_guard = AbortOnDrop(srv_handle);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("bf_hop_budget.db")).unwrap();
    let acc = make_test_sa_account_with_token_uri("acc_hop", String::new());
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_hop".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DriveHop".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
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

    // Build a 31-node chain: chain_0 -> chain_1 -> ... -> chain_30 -> missing_top.
    // The deep orphan starts at missing_low (1 hop to fetch missing_low -> chain_0),
    // leaving 31 remaining hops to walk chain_0..chain_30 and exhausting the 32-hop budget
    // before reaching missing_top.
    // The shallower orphan starts directly at chain_0 with the full 32-hop budget and
    // must still walk chain_0..chain_30 (31 hops) and fetch missing_top.
    let mut tree_nodes = Vec::with_capacity(31);
    for i in 0..31usize {
        let parent_id = if i == 30 {
            "missing_top".to_string()
        } else {
            format!("chain_{}", i + 1)
        };
        tree_nodes.push(CloudNode {
            id: format!("chain_{}", i),
            drive_id: "drv_hop".into(),
            parent_id,
            name: format!("C{}", i),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
    }
    db.replace_drive_tree(&drive, &tree_nodes).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.seed_test_access_token(&acc.id, "test-hop-token");
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let make_staged = |id: &str, parent_id: &str, name: &str| {
        let node = CloudNode {
            id: id.into(),
            drive_id: "drv_hop".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        crate::engine::incremental::StagedChange {
            entry: crate::gdrive::DriveChangeEntry {
                file_id: id.into(),
                removed_or_trashed: false,
                node: Some(node),
            },
            is_dir: false,
            old_path: None,
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
        }
    };

    let staged_alive = vec![
        make_staged("deep_orphan", "missing_low", "deep.mkv"),
        make_staged("shallow_orphan", "chain_0", "shallow.mkv"),
    ];

    let (mut overlay, node_ids) = coord
        .backfill_missing_ancestors(&drive, &acc, &staged_alive, true, None)
        .await
        .unwrap();

    assert_eq!(state.deep_missing_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(
        state.top_missing_fetches.load(Ordering::SeqCst),
        1,
        "shallower orphan starting at chain_0 must not be skipped after deep orphan exhausted hop budget"
    );

    let bdb = db.blocking();
    let resolved = overlay
        .resolve_node_paths_batch_cached(&bdb, &node_ids)
        .unwrap();
    assert!(
        resolved[0]
            .as_deref()
            .is_some_and(|p| p.starts_with("/DriveHop/TopDir/") && p.ends_with("/LowDir/deep.mkv")),
        "expected deep_orphan to resolve after missing_top backfill, got {:?}",
        resolved[0]
    );
    assert!(
        resolved[1]
            .as_deref()
            .is_some_and(|p| p.starts_with("/DriveHop/TopDir/") && p.ends_with("/C0/shallow.mkv")),
        "expected shallow_orphan to resolve after missing_top backfill, got {:?}",
        resolved[1]
    );
}

#[test]
fn test_overlay_find_folder_id_by_path_windows_sanitized_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("overlay_win_lookup.db")).unwrap();
    let bdb = db.blocking();
    let make_dir = |id: &str, parent_id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    bdb.upsert_nodes_batch(&[
        make_dir("drv1", "", "gd"),
        make_dir("dir_db", "drv1", "Mission: Impossible"),
        make_dir("dir_dot", "dir_db", "Mr."),
    ])
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(make_dir("dir_ov", "dir_dot", "CON"));

    let win_path = "/gd/Mission\u{FF1A} Impossible/Mr\u{FF0E}/_CON";
    assert_eq!(
        overlay
            .find_folder_id_by_path_with_mode(&bdb, "drv1", win_path, true)
            .unwrap()
            .as_deref(),
        Some("dir_ov")
    );
    assert_eq!(
        overlay
            .find_folder_id_by_path_with_mode(&bdb, "drv1", win_path, false)
            .unwrap(),
        None
    );
}

fn reference_overlay_subtree_walk(
    overlay: &StagedTreeOverlay,
    db: &crate::db::BlockingReadDb,
    drive_id: &str,
    root_folder_id: &str,
) -> std::collections::BTreeSet<(String, String, String, bool, String)> {
    let mut out = std::collections::BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    let mut visited_dirs = std::collections::HashSet::new();
    visited_dirs.insert(root_folder_id.to_string());
    queue.push_back((root_folder_id.to_string(), String::new()));

    while let Some((dir_id, prefix)) = queue.pop_front() {
        let mut children: std::collections::HashMap<String, CloudNode> =
            std::collections::HashMap::new();
        for db_child in db.list_direct_children_alive(drive_id, &dir_id).unwrap() {
            if overlay.deleted_id_set.contains(&db_child.id) {
                continue;
            }
            if let Some(ov) = overlay.upserted.get(&db_child.id) {
                if !ov.trashed && ov.parent_id == dir_id {
                    children.insert(ov.id.clone(), ov.clone());
                }
            } else {
                children.insert(db_child.id.clone(), db_child);
            }
        }
        for ov in overlay.upserted.values() {
            if ov.drive_id == drive_id
                && ov.parent_id == dir_id
                && !ov.trashed
                && !overlay.deleted_id_set.contains(&ov.id)
            {
                children.insert(ov.id.clone(), ov.clone());
            }
        }
        for child in children.into_values() {
            let seg = Database::sanitize_drive_segment(&child.name);
            let rel = if prefix.is_empty() {
                seg
            } else {
                format!("{}/{}", prefix, seg)
            };
            if child.is_dir && visited_dirs.insert(child.id.clone()) {
                queue.push_back((child.id.clone(), rel.clone()));
            }
            out.insert((child.id, child.parent_id, child.name, child.is_dir, rel));
        }
    }
    out
}

#[test]
fn test_staged_overlay_subtree_parity_against_reference_walk() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("ov_parity.db")).unwrap();
    let bdb = db.blocking();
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    bdb.upsert_drive(&drive).unwrap();

    let mk = |id: &str, parent_id: &str, name: &str, is_dir: bool, trashed: bool| CloudNode {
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
            mk("root_a", "drv1", "RootA", true, false),
            mk("dup_dir_1", "root_a", "Season1", true, false),
            mk("dup_dir_2", "root_a", "Season1", true, false),
            mk("f_dup_1", "dup_dir_1", "E01.mkv", false, false),
            mk("f_dup_2", "dup_dir_2", "E01.mkv", false, false),
            mk("f_rename", "dup_dir_1", "Old.mkv", false, false),
            mk("dir_del", "root_a", "DelDir", true, false),
            mk("f_under_del", "dir_del", "gone.mkv", false, false),
            mk("f_db_trash", "dup_dir_2", "trashed.mkv", false, true),
            mk("f_ov_trash", "dup_dir_2", "ov_trash.mkv", false, false),
            mk("dir_moved_out", "root_a", "Out", true, false),
            mk("f_moved_out", "dir_moved_out", "out.mkv", false, false),
            mk("root_b", "drv1", "RootB", true, false),
            mk("dir_reparented", "root_b", "Reparented", true, false),
            mk("dir_reparented_sub", "dir_reparented", "Sub", true, false),
            mk("f_reparented", "dir_reparented_sub", "in.mkv", false, false),
        ],
    )
    .unwrap();

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(mk("f_inserted", "dup_dir_1", "New.mkv", false, false));
    overlay.upsert(mk("f_rename", "dup_dir_1", "Renamed.mkv", false, false));
    overlay.upsert(mk("f_ov_trash", "dup_dir_2", "ov_trash.mkv", false, true));
    overlay.mark_deleted_dir("dir_del".into());
    overlay.upsert(mk("dir_moved_out", "root_b", "Out", true, false));
    overlay.upsert(mk("dir_reparented", "dup_dir_2", "Reparented", true, false));

    let to_set = |items: Vec<(CloudNode, String)>| {
        items
            .into_iter()
            .map(|(n, rel)| (n.id, n.parent_id, n.name, n.is_dir, rel))
            .collect::<std::collections::BTreeSet<_>>()
    };

    let expected_a = reference_overlay_subtree_walk(&overlay, &bdb, "drv1", "root_a");
    let expected_b = reference_overlay_subtree_walk(&overlay, &bdb, "drv1", "root_b");

    let actual_a = to_set(
        overlay
            .list_subtree_files_with_rel_path(&bdb, "drv1", "root_a")
            .unwrap(),
    );
    assert_eq!(actual_a, expected_a);

    let mut batched = overlay
        .list_subtrees_files_with_rel_path_batch(
            &bdb,
            "drv1",
            &["root_a".to_string(), "root_b".to_string()],
        )
        .unwrap();
    assert_eq!(to_set(batched.remove("root_a").unwrap()), expected_a);
    assert_eq!(to_set(batched.remove("root_b").unwrap()), expected_b);
}

#[test]
fn test_staged_overlay_subtree_query_count_is_bounded_o1() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("ov_o1_queries.db")).unwrap();
    let bdb = db.blocking();
    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "a1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    bdb.upsert_drive(&drive).unwrap();

    let mk = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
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

    let mut nodes = vec![
        mk("root_dir", "drv1", "Root", true),
        mk("ext_dir", "drv1", "ExtDir", true),
        mk("ext_file", "ext_dir", "ext.mkv", false),
    ];
    let mut dir_paths: Vec<(String, String)> = Vec::new();
    for i in 0..200usize {
        let dir_id = format!("dir_{:03}", i);
        let (parent_id, path) = if i < 20 {
            ("root_dir".to_string(), format!("/Drive/Root/D{:03}", i))
        } else {
            let p_idx = (i - 20) % 20;
            (
                format!("dir_{:03}", p_idx),
                format!("/Drive/Root/D{:03}/D{:03}", p_idx, i),
            )
        };
        nodes.push(mk(&dir_id, &parent_id, &format!("D{:03}", i), true));
        nodes.push(mk(
            &format!("file_{:03}", i),
            &dir_id,
            &format!("ep_{:03}.mkv", i),
            false,
        ));
        dir_paths.push((dir_id, path));
    }
    bdb.replace_drive_tree(&drive, &nodes).unwrap();

    let mut overlay = StagedTreeOverlay::default();
    db.reset_query_stats();
    let walked = overlay
        .list_subtree_files_with_rel_path(&bdb, "drv1", "root_dir")
        .unwrap();
    let single_stats = db.query_stats();
    assert_eq!(walked.len(), 400);
    assert_eq!(single_stats.list_direct_children_alive_calls, 0);
    assert_eq!(single_stats.list_active_descendants_for_dirs_calls, 1);

    let changes: Vec<ResolvedCloudChange> = dir_paths
        .iter()
        .take(50)
        .map(|(dir_id, path)| ResolvedCloudChange {
            file_id: dir_id.clone(),
            is_dir: true,
            old_path: None,
            new_path: Some(path.clone()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();
    db.reset_query_stats();
    let snap = SyncCoordinator::build_incremental_apply_snapshot(&bdb, "drv1", &changes, &overlay);
    let snap_stats = db.query_stats();
    assert_eq!(snap.dir_subtrees.len(), 50);
    assert_eq!(snap_stats.list_direct_children_alive_calls, 0);
    assert_eq!(snap_stats.list_active_descendants_for_dirs_calls, 1);

    // Reparenting an outside directory into the 200-dir tree adds one batched frontier query
    overlay.upsert(mk("ext_dir", "dir_000", "ExtDir", true));
    db.reset_query_stats();
    let with_reparent = overlay
        .list_subtree_files_with_rel_path(&bdb, "drv1", "root_dir")
        .unwrap();
    let reparent_stats = db.query_stats();
    assert_eq!(with_reparent.len(), 402);
    assert_eq!(reparent_stats.list_direct_children_alive_calls, 0);
    assert_eq!(reparent_stats.list_active_descendants_for_dirs_calls, 2);
}
