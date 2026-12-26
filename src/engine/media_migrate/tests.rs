use super::fs_move::{
    count_local_media_for_item, is_inside_move_stash, move_file_with_policy,
    move_local_folder_tree, move_single_video_paired_local_files, prune_empty_dirs_up_to,
    LocalMoveOptions,
};
use super::plan::match_cloud_path_to_task;
use super::stash::{build_fingerprint_json, fingerprint_matches_incoming, stash_ttl_secs};
use super::strm_rewrite::{
    rewrite_single_strm_content, rewrite_strm_file_with_prefix, should_generate_strm_for_file,
    task_exclude_keywords, task_video_ext_set,
};
use super::*;
use crate::db::{CrossDriveMoveStashRecord, Database};
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{AppConfig, CloudLinkType, CloudNode, DriveRecord, StrmMode, SyncTask};
use std::collections::HashSet;
use std::path::Path;
use tempfile::TempDir;

async fn setup_test_coord(tmp: &TempDir) -> SyncCoordinator {
    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    SyncCoordinator::new(db, gdrive, dispatcher)
}

fn make_drive(drive_id: &str, name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: "acc-1".to_string(),
        watch_account_id: String::new(),
        drive_name: name.to_string(),
        is_team_drive: true,
        start_page_token: "100".to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        remark: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_calibrated_at: None,
        pull_stream_cap: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn make_task(
    id: &str,
    name: &str,
    drive_id: &str,
    monitor_prefix: &str,
    strm_dir: &Path,
    mode: StrmMode,
) -> SyncTask {
    SyncTask {
        id: id.to_string(),
        name: name.to_string(),
        drive_id: drive_id.to_string(),
        cloud_monitor_path: monitor_prefix.to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        strm_mode: mode,
        local_mount_root: "/mnt/cloud".to_string(),
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244".to_string(),
        enabled: true,
        ..SyncTask::default()
    }
}

fn make_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    md5: &str,
    size: i64,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".to_string()
        } else {
            "video/x-matroska".to_string()
        },
        is_dir,
        size,
        md5_checksum: md5.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

#[test]
fn test_move_local_folder_tree_and_conflict_policies() {
    let tmp = TempDir::new().unwrap();
    let src_root = tmp.path().join("src_root");
    let dst_root = tmp.path().join("dst_root");
    let src_show = src_root.join("ShowA");
    let dst_show = dst_root.join("ShowA");
    std::fs::create_dir_all(src_show.join("Season 1")).unwrap();
    std::fs::create_dir_all(&dst_show).unwrap();

    std::fs::write(src_show.join("tvshow.nfo"), "src-nfo").unwrap();
    std::fs::write(src_show.join("poster.jpg"), "src-poster").unwrap();
    std::fs::write(src_show.join("Season 1").join("ep01.strm"), "/old/ep01.mkv").unwrap();
    std::fs::write(src_show.join("Season 1").join("ep01.zh.ass"), "sub-content").unwrap();
    std::fs::write(dst_show.join("tvshow.nfo"), "existing-dst-nfo").unwrap();

    let counts = move_local_folder_tree(
        &src_show,
        &dst_show,
        &src_root,
        LocalMoveOptions::new(
            LocalMoveConflictPolicy::SkipExisting,
            NonTaskStrmMode::RewritePrefix,
            "/old",
            "/new",
        ),
    )
    .unwrap();

    assert_eq!(counts.moved_meta_files, 2);
    assert_eq!(counts.rewritten_strms, 1);
    assert_eq!(counts.skipped_conflicts, 1);
    assert_eq!(
        std::fs::read_to_string(dst_show.join("tvshow.nfo")).unwrap(),
        "existing-dst-nfo"
    );
    assert_eq!(
        std::fs::read_to_string(dst_show.join("poster.jpg")).unwrap(),
        "src-poster"
    );
    assert_eq!(
        std::fs::read_to_string(dst_show.join("Season 1").join("ep01.zh.ass")).unwrap(),
        "sub-content"
    );
    assert_eq!(
        std::fs::read_to_string(dst_show.join("Season 1").join("ep01.strm")).unwrap(),
        "/new/ep01.mkv"
    );
    assert!(!src_show.exists());
}

#[test]
fn test_move_single_video_paired_local_files_and_prefix_rewrite() {
    let tmp = TempDir::new().unwrap();
    let src_root = tmp.path().join("src_root");
    let src_dir = src_root.join("S01");
    let dst_dir = tmp.path().join("dst_root").join("S01");
    std::fs::create_dir_all(&src_dir).unwrap();

    std::fs::write(
        src_dir.join("Show S01E01.strm"),
        "/airing/S01/Show S01E01.mkv",
    )
    .unwrap();
    std::fs::write(src_dir.join("Show S01E01.nfo"), "ep1-nfo").unwrap();
    std::fs::write(src_dir.join("Show S01E01.sc.ass"), "ep1-sub").unwrap();
    std::fs::write(
        src_dir.join("Show S01E02.strm"),
        "/airing/S01/Show S01E02.mkv",
    )
    .unwrap();
    std::fs::write(src_dir.join("Show S01E02.nfo"), "ep2-nfo").unwrap();

    let inspect_counts = count_local_media_for_item(
        &src_dir.join("Show S01E01.mkv"),
        Some(&dst_dir.join("Show S01E01.mkv")),
        false,
        "Show S01E01.mkv",
    );
    assert_eq!(inspect_counts.strm_count, 1);
    assert_eq!(inspect_counts.meta_count, 2);
    assert_eq!(inspect_counts.conflict_count, 0);

    let counts = move_single_video_paired_local_files(
        &src_dir,
        &dst_dir,
        "Show S01E01.mkv",
        &src_root,
        LocalMoveOptions::new(
            LocalMoveConflictPolicy::Overwrite,
            NonTaskStrmMode::RewritePrefix,
            "/airing",
            "/archive",
        ),
    )
    .unwrap();

    assert_eq!(counts.moved_meta_files, 2);
    assert_eq!(counts.rewritten_strms, 1);
    assert!(dst_dir.join("Show S01E01.nfo").exists());
    assert!(dst_dir.join("Show S01E01.sc.ass").exists());
    assert_eq!(
        std::fs::read_to_string(dst_dir.join("Show S01E01.strm")).unwrap(),
        "/archive/S01/Show S01E01.mkv"
    );
    assert!(src_dir.join("Show S01E02.strm").exists());
    assert!(src_dir.join("Show S01E02.nfo").exists());
    assert_eq!(
        rewrite_single_strm_content("http://a/old/x.mkv", "http://a/old", "http://b/new"),
        "http://b/new/x.mkv"
    );
}

#[tokio::test]
async fn test_inspect_and_execute_fm_move_cross_drive_dual_tasks() {
    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;
    let src_strm_root = tmp.path().join("strm_airing");
    let dst_strm_root = tmp.path().join("strm_archive");
    std::fs::create_dir_all(src_strm_root.join("ShowA")).unwrap();
    std::fs::create_dir_all(&dst_strm_root).unwrap();

    std::fs::write(
        src_strm_root.join("ShowA").join("tvshow.nfo"),
        "scraped-nfo",
    )
    .unwrap();
    std::fs::write(
        src_strm_root.join("ShowA").join("ep01.strm"),
        "/mnt/cloud/ShowA/ep01.mkv",
    )
    .unwrap();

    let d_src = make_drive("drv-air", "AiringDrive");
    let d_dst = make_drive("drv-arc", "ArchiveDrive");
    coord.db.upsert_drive(&d_src).await.unwrap();
    coord.db.upsert_drive(&d_dst).await.unwrap();

    let t_src = make_task(
        "task-air",
        "追新动漫",
        "drv-air",
        "/AiringDrive/Anime",
        &src_strm_root,
        StrmMode::Local,
    );
    let t_dst = make_task(
        "task-arc",
        "完结动漫",
        "drv-arc",
        "/ArchiveDrive/Done",
        &dst_strm_root,
        StrmMode::Cloud,
    );
    coord.db.upsert_task(&t_src).await.unwrap();
    coord.db.upsert_task(&t_dst).await.unwrap();

    coord
        .db
        .replace_drive_tree(
            &d_src,
            &[
                make_node("f-anime", "drv-air", "drv-air", "Anime", true, "", 0),
                make_node("f-show", "drv-air", "f-anime", "ShowA", true, "", 0),
                make_node(
                    "f-ep1",
                    "drv-air",
                    "f-show",
                    "ep01.mkv",
                    false,
                    "md5-1",
                    20 * 1024 * 1024,
                ),
            ],
        )
        .await
        .unwrap();
    coord
        .db
        .replace_drive_tree(
            &d_dst,
            &[make_node(
                "f-done", "drv-arc", "drv-arc", "Done", true, "", 0,
            )],
        )
        .await
        .unwrap();

    let inspect = inspect_fm_move_migration(
        &coord,
        &FmMoveInspectReq {
            src_drive_id: "drv-air".to_string(),
            item_ids: vec!["f-show".to_string()],
            dst_drive_id: "drv-arc".to_string(),
            dst_folder_id: "f-done".to_string(),
            dst_path: "/ArchiveDrive/Done".to_string(),
            custom_src_local_dir: String::new(),
            custom_dst_local_dir: String::new(),
        },
    )
    .await
    .unwrap();

    assert!(!inspect.same_drive);
    assert_eq!(inspect.src_task.as_ref().unwrap().task_id, "task-air");
    assert_eq!(inspect.dst_task.as_ref().unwrap().task_id, "task-arc");
    assert_eq!(inspect.local_meta_count, 1);
    assert_eq!(inspect.local_strm_count, 1);
    assert!(inspect.default_enabled);

    let summary = execute_fm_move_migration(
        &coord,
        "drv-air",
        "drv-arc",
        &FmMoveMigrationOpts {
            enabled: true,
            conflict_policy: LocalMoveConflictPolicy::SkipExisting,
            strm_mode: NonTaskStrmMode::RegenerateByTask,
            refresh_emby: false,
            refresh_rclone: false,
            ..Default::default()
        },
        &[CloudMovedItem {
            file_id: "f-show".to_string(),
            item_name: "ShowA".to_string(),
            is_dir: true,
            src_cloud_path: "/AiringDrive/Anime/ShowA".to_string(),
            dst_cloud_path: "/ArchiveDrive/Done/ShowA".to_string(),
        }],
    )
    .await
    .unwrap();

    assert_eq!(summary.moved_meta_files, 1);
    assert_eq!(summary.regenerated_strms, 1);
    assert_eq!(
        std::fs::read_to_string(dst_strm_root.join("ShowA").join("tvshow.nfo")).unwrap(),
        "scraped-nfo"
    );
    let new_strm = std::fs::read_to_string(dst_strm_root.join("ShowA").join("ep01.strm")).unwrap();
    assert!(new_strm.contains("http://127.0.0.1:5244/d/ArchiveDrive/Done/ShowA/ep01.mkv"));
    assert!(!src_strm_root.join("ShowA").exists());

    let cfg = coord.db.load_config().unwrap();
    let skip_set = reconcile_incremental_moves_before_plan(
        &coord,
        &cfg,
        &d_src,
        &[ResolvedCloudChange {
            file_id: "f-show".to_string(),
            is_dir: true,
            old_path: Some("/AiringDrive/Anime/ShowA".to_string()),
            new_path: None,
            old_parent_id: "f-anime".to_string(),
            old_name: "ShowA".to_string(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 1,
        }],
        &IncrementalApplySnapshot::default(),
        false,
        None,
    )
    .await
    .unwrap();
    assert!(skip_set.skip_delete_file_ids.contains("f-show"));
}

#[tokio::test]
async fn test_cross_drive_source_first_stash_and_target_reclaim() {
    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;
    let src_root = tmp.path().join("strm_a");
    let dst_root = tmp.path().join("strm_b");
    std::fs::create_dir_all(src_root.join("ShowX")).unwrap();
    std::fs::create_dir_all(&dst_root).unwrap();
    std::fs::write(
        src_root.join("ShowX").join("tvshow.nfo"),
        "unique-local-nfo",
    )
    .unwrap();
    std::fs::write(src_root.join("ShowX").join("ep01.strm"), "/old/ep01.mkv").unwrap();

    let d_a = make_drive("drv-a", "DriveA");
    let d_b = make_drive("drv-b", "DriveB");
    coord.db.upsert_drive(&d_a).await.unwrap();
    coord.db.upsert_drive(&d_b).await.unwrap();
    let t_a = make_task(
        "t-a",
        "TaskA",
        "drv-a",
        "/DriveA/New",
        &src_root,
        StrmMode::Local,
    );
    let t_b = make_task(
        "t-b",
        "TaskB",
        "drv-b",
        "/DriveB/Done",
        &dst_root,
        StrmMode::Cloud,
    );
    coord.db.upsert_task(&t_a).await.unwrap();
    coord.db.upsert_task(&t_b).await.unwrap();

    let cfg = coord.db.load_config().unwrap();
    let ep_node = make_node(
        "ep-node-1",
        "drv-a",
        "dir-shared-id",
        "ep01.mkv",
        false,
        "md5-xyz",
        20 * 1024 * 1024,
    );
    let mut src_snap = IncrementalApplySnapshot::default();
    src_snap.dir_subtrees.insert(
        "dir-shared-id".to_string(),
        vec![(ep_node.clone(), "ep01.mkv".to_string())],
    );

    let stashed = stash_incremental_removed_changes(
        &coord,
        &cfg,
        &d_a,
        &[t_a],
        &HashSet::new(),
        &[ResolvedCloudChange {
            file_id: "dir-shared-id".to_string(),
            is_dir: true,
            old_path: Some("/DriveA/New/ShowX".to_string()),
            new_path: None,
            old_parent_id: "root".to_string(),
            old_name: "ShowX".to_string(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 1,
        }],
        &src_snap,
        &MigratedChangeSet::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(stashed, 1);
    assert!(!src_root.join("ShowX").join("tvshow.nfo").exists());
    assert!(src_root.join("ShowX").join("ep01.strm").exists());

    let mut dst_snap = IncrementalApplySnapshot::default();
    let mut ep_b = ep_node;
    ep_b.id = "ep-node-copied-id".to_string();
    ep_b.drive_id = "drv-b".to_string();
    dst_snap.dir_subtrees.insert(
        "dir-copied-id".to_string(),
        vec![(ep_b, "ep01.mkv".to_string())],
    );

    let reclaimed = reconcile_incremental_moves_before_plan(
        &coord,
        &cfg,
        &d_b,
        &[ResolvedCloudChange {
            file_id: "dir-copied-id".to_string(),
            is_dir: true,
            old_path: None,
            new_path: Some("/DriveB/Done/ShowX".to_string()),
            old_parent_id: String::new(),
            old_name: "ShowX".to_string(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(make_node(
                "dir-copied-id",
                "drv-b",
                "root",
                "ShowX",
                true,
                "",
                0,
            )),
            deleted_subtree_files: 0,
        }],
        &dst_snap,
        false,
        None,
    )
    .await
    .unwrap();

    assert_eq!(reclaimed.migrated_count, 1);
    assert_eq!(
        std::fs::read_to_string(dst_root.join("ShowX").join("tvshow.nfo")).unwrap(),
        "unique-local-nfo"
    );
    let dst_strm = std::fs::read_to_string(dst_root.join("ShowX").join("ep01.strm")).unwrap();
    assert!(dst_strm.contains("/DriveB/Done/ShowX/ep01.mkv"));
}

#[tokio::test]
async fn test_sweep_expired_move_stashes_cleans_disk_and_db() {
    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;
    let stash_dir = tmp
        .path()
        .join("strm")
        .join(MOVE_STASH_DIR_NAME)
        .join("expired-1");
    std::fs::create_dir_all(&stash_dir).unwrap();
    std::fs::write(stash_dir.join("poster.jpg"), "old-poster").unwrap();

    coord
        .db
        .insert_cross_drive_move_stash(crate::db::CrossDriveMoveStashRecord {
            id: "expired-1".to_string(),
            src_drive_id: "drv-a".to_string(),
            src_task_id: "t-a".to_string(),
            file_id: "f-old".to_string(),
            is_dir: true,
            item_name: "OldShow".to_string(),
            src_rel_path: "OldShow".to_string(),
            src_local_path: String::new(),
            stash_dir_path: stash_dir.to_string_lossy().to_string(),
            fingerprint_json: "[]".to_string(),
            meta_count: 1,
            created_at: 100,
            expires_at: 200,
            claimed_by_drive_id: String::new(),
            claimed_at: None,
        })
        .await
        .unwrap();

    let swept = sweep_expired_move_stashes(&coord).await.unwrap();
    assert_eq!(swept, 1);
    assert!(!stash_dir.exists());
}

#[tokio::test]
async fn test_intra_task_cross_folder_move_preserves_strm_for_incremental_engine() {
    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;
    let strm_root = tmp.path().join("strm_single");
    let inbox = strm_root.join("Inbox");
    let archive = strm_root.join("Archive");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::create_dir_all(&archive).unwrap();

    std::fs::write(inbox.join("Ep01.strm"), "/mnt/cloud/Inbox/Ep01.mkv").unwrap();
    std::fs::write(inbox.join("Ep01.nfo"), "local-nfo").unwrap();

    let drv = make_drive("drv-1", "MediaDrive");
    coord.db.upsert_drive(&drv).await.unwrap();
    let task = make_task(
        "task-1",
        "SingleTask",
        "drv-1",
        "/MediaDrive/Library",
        &strm_root,
        StrmMode::Local,
    );
    coord.db.upsert_task(&task).await.unwrap();

    let cfg = coord.db.load_config().unwrap();
    let res = reconcile_incremental_moves_before_plan(
        &coord,
        &cfg,
        &drv,
        &[ResolvedCloudChange {
            file_id: "vid-1".to_string(),
            is_dir: false,
            old_path: Some("/MediaDrive/Library/Inbox/Ep01.mkv".to_string()),
            new_path: Some("/MediaDrive/Library/Archive/Ep01.mkv".to_string()),
            old_parent_id: "fld-inbox".to_string(),
            old_name: "Ep01.mkv".to_string(),
            old_md5: String::new(),
            old_size: 4096,
            new_node: Some(make_node(
                "vid-1", "drv-1", "fld-arch", "Ep01.mkv", false, "", 4096,
            )),
            deleted_subtree_files: 0,
        }],
        &IncrementalApplySnapshot::default(),
        false,
        None,
    )
    .await
    .unwrap();

    assert!(res.skip_delete_file_ids.is_empty());
    assert!(res.skip_delete_rel_paths.is_empty());
    assert!(inbox.join("Ep01.strm").exists());
    assert!(!archive.join("Ep01.strm").exists());
    assert!(!inbox.join("Ep01.nfo").exists());
    assert_eq!(
        std::fs::read_to_string(archive.join("Ep01.nfo")).unwrap(),
        "local-nfo"
    );
}

#[test]
fn test_conflict_policy_from_str_lossy_and_strm_rewrite_helpers() {
    assert_eq!(
        LocalMoveConflictPolicy::from_str_lossy("keep_newer"),
        LocalMoveConflictPolicy::KeepNewer
    );
    assert_eq!(
        LocalMoveConflictPolicy::from_str_lossy("  KEEP_NEWER "),
        LocalMoveConflictPolicy::KeepNewer
    );
    assert_eq!(
        LocalMoveConflictPolicy::from_str_lossy("OverWrite"),
        LocalMoveConflictPolicy::Overwrite
    );
    assert_eq!(
        LocalMoveConflictPolicy::from_str_lossy("unknown"),
        LocalMoveConflictPolicy::SkipExisting
    );
    assert_eq!(
        LocalMoveConflictPolicy::from_str_lossy(""),
        LocalMoveConflictPolicy::SkipExisting
    );

    // Prefix rewrite handles exact match, backslash normalization, and non-matching fallback.
    assert_eq!(
        rewrite_single_strm_content("  /old/a/ep.mkv\n", "/old", "/new"),
        "/new/a/ep.mkv"
    );
    assert_eq!(
        rewrite_single_strm_content(r"C:\media\old\ep.mkv", "C:/media/old", "D:/media/new"),
        "D:/media/new/ep.mkv"
    );
    assert_eq!(
        rewrite_single_strm_content("/other/ep.mkv", "/old", "/new"),
        "/other/ep.mkv"
    );

    let tmp = TempDir::new().unwrap();
    let src_strm = tmp.path().join("src.strm");
    let dst_strm = tmp.path().join("nested").join("dst.strm");
    std::fs::write(&src_strm, "/old/movie.mkv").unwrap();

    // Blank from_prefix preserves content and reports unchanged.
    assert!(!rewrite_strm_file_with_prefix(&src_strm, &dst_strm, "  ", "/new").unwrap());
    assert_eq!(
        std::fs::read_to_string(&dst_strm).unwrap(),
        "/old/movie.mkv"
    );

    // Matching prefix rewrites content and reports changed.
    assert!(rewrite_strm_file_with_prefix(&src_strm, &dst_strm, "/old", "/new").unwrap());
    assert_eq!(
        std::fs::read_to_string(&dst_strm).unwrap(),
        "/new/movie.mkv"
    );
}

#[test]
fn test_should_generate_strm_for_file_filters() {
    let tmp = TempDir::new().unwrap();
    let mut task = make_task(
        "t1",
        "T1",
        "drv-1",
        "/Drive/Lib",
        tmp.path(),
        StrmMode::Local,
    );
    task.exclude_keywords = "sample;trailer".to_string();
    task.min_video_size_mb = 50;
    let exts = task_video_ext_set(&task);
    let kws = task_exclude_keywords(&task);

    assert!(!should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "poster.jpg",
        "Show/poster.jpg",
        100 * 1024 * 1024
    ));
    assert!(!should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "00001.m2ts",
        "Movie/BDMV/STREAM/00001.m2ts",
        100 * 1024 * 1024
    ));
    assert!(!should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "movie-sample.mkv",
        "Movie/movie-sample.mkv",
        100 * 1024 * 1024
    ));
    assert!(!should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "short.mkv",
        "Movie/short.mkv",
        10 * 1024 * 1024
    ));
    // Unknown size (0) and size >= min_video_size_mb are allowed.
    assert!(should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "ep01.mkv",
        "Show/ep01.mkv",
        0
    ));
    assert!(should_generate_strm_for_file(
        &task,
        &exts,
        &kws,
        "ep01.mkv",
        "Show/ep01.mkv",
        50 * 1024 * 1024
    ));
}

#[test]
fn test_fs_move_protect_subtitles_stash_skip_same_path_and_prune() {
    let tmp = TempDir::new().unwrap();
    let src_root = tmp.path().join("src_root");
    let dst_root = tmp.path().join("dst_root");
    let src_show = src_root.join("ShowSub");
    let dst_show = dst_root.join("ShowSub");
    let stash_nested = src_show.join(MOVE_STASH_DIR_NAME).join("s1");
    std::fs::create_dir_all(&stash_nested).unwrap();

    std::fs::write(src_show.join("tvshow.nfo"), "nfo").unwrap();
    std::fs::write(src_show.join("ep01.zh.ass"), "sub").unwrap();
    std::fs::write(src_show.join("ep01.strm"), "/old/ep01.mkv").unwrap();
    std::fs::write(stash_nested.join("ignored.nfo"), "stashed").unwrap();

    assert!(is_inside_move_stash(Path::new(
        ".strmflow_migrate_stash/s1/ignored.nfo"
    )));
    assert!(!is_inside_move_stash(Path::new("ShowSub/tvshow.nfo")));

    // Inspect skips files inside MOVE_STASH_DIR_NAME.
    let inspect = count_local_media_for_item(&src_show, Some(&dst_show), true, "ShowSub");
    assert_eq!(inspect.strm_count, 1);
    assert_eq!(inspect.meta_count, 2);

    // Moving with protect_subtitles and MetaOnly moves only non-subtitle metadata and keeps strm/sub/stash.
    let counts = move_local_folder_tree(
        &src_show,
        &dst_show,
        &src_root,
        LocalMoveOptions::new(
            LocalMoveConflictPolicy::Overwrite,
            NonTaskStrmMode::MetaOnly,
            "",
            "",
        )
        .with_protect_subtitles(true),
    )
    .unwrap();
    assert_eq!(counts.moved_meta_files, 1);
    assert_eq!(counts.removed_old_strms, 0);
    assert!(dst_show.join("tvshow.nfo").exists());
    assert!(!dst_show.join("ep01.zh.ass").exists());
    assert!(src_show.join("ep01.zh.ass").exists());
    assert!(src_show.join("ep01.strm").exists());
    assert!(stash_nested.join("ignored.nfo").exists());

    // Moving a file onto itself is a safe no-op that preserves the file.
    let self_file = dst_show.join("tvshow.nfo");
    assert!(
        !move_file_with_policy(&self_file, &self_file, LocalMoveConflictPolicy::Overwrite).unwrap()
    );
    assert_eq!(std::fs::read_to_string(&self_file).unwrap(), "nfo");

    // prune_empty_dirs_up_to removes empty nested dirs without removing stop_root.
    let deep_empty = tmp.path().join("prune_root").join("a").join("b").join("c");
    std::fs::create_dir_all(&deep_empty).unwrap();
    let stop_root = tmp.path().join("prune_root");
    prune_empty_dirs_up_to(&deep_empty, &stop_root);
    assert!(!stop_root.join("a").exists());
    assert!(stop_root.exists());
}

#[test]
fn test_stash_ttl_clamping_fingerprint_cap_and_matching_rules() {
    let mut cfg = AppConfig::default();
    cfg.strm_defaults.cross_drive_stash_ttl_minutes = 0;
    assert_eq!(stash_ttl_secs(&cfg), 60);
    cfg.strm_defaults.cross_drive_stash_ttl_minutes = 999;
    assert_eq!(stash_ttl_secs(&cfg), 120 * 60);
    cfg.strm_defaults.cross_drive_stash_ttl_minutes = 15;
    assert_eq!(stash_ttl_secs(&cfg), 15 * 60);

    // build_fingerprint_json skips directories and caps at 64 entries.
    let mut many_files = vec![(
        make_node("dir-0", "d1", "r", "Sub", true, "", 0),
        "Sub".to_string(),
    )];
    for i in 0..70 {
        many_files.push((
            make_node(
                &format!("f-{i}"),
                "d1",
                "r",
                &format!("ep{i}.mkv"),
                false,
                &format!("md5-{i}"),
                1000 + i,
            ),
            format!("ep{i}.mkv"),
        ));
    }
    let fp_json = build_fingerprint_json(&many_files);
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&fp_json).unwrap();
    assert_eq!(parsed.len(), 64);

    let rec = CrossDriveMoveStashRecord {
        id: "st-1".to_string(),
        src_drive_id: "drv-a".to_string(),
        src_task_id: "t-a".to_string(),
        file_id: "root-id-1".to_string(),
        is_dir: true,
        item_name: "MyShow".to_string(),
        src_rel_path: "MyShow".to_string(),
        src_local_path: String::new(),
        stash_dir_path: String::new(),
        fingerprint_json: build_fingerprint_json(&[
            (
                make_node(
                    "child-1",
                    "drv-a",
                    "root-id-1",
                    "ep01.mkv",
                    false,
                    "md5-ep1",
                    5000,
                ),
                "ep01.mkv".to_string(),
            ),
            (
                make_node("child-2", "drv-a", "root-id-1", "ep02.mkv", false, "", 6000),
                "ep02.mkv".to_string(),
            ),
        ]),
        meta_count: 1,
        created_at: 100,
        expires_at: 999,
        claimed_by_drive_id: String::new(),
        claimed_at: None,
    };

    // Type mismatch always returns false.
    assert!(!fingerprint_matches_incoming(
        &rec,
        "root-id-1",
        "MyShow",
        false,
        &[]
    ));
    // Direct file_id match returns true even with empty incoming files.
    assert!(fingerprint_matches_incoming(
        &rec,
        "root-id-1",
        "Renamed",
        true,
        &[]
    ));
    // Subtree file_id match succeeds even if folder was renamed.
    assert!(fingerprint_matches_incoming(
        &rec,
        "new-root",
        "DifferentName",
        true,
        &[(
            make_node("child-1", "drv-b", "new-root", "ep01.mkv", false, "", 1),
            "ep01.mkv".to_string()
        )]
    ));
    // Name mismatch prevents MD5/size fallback.
    assert!(!fingerprint_matches_incoming(
        &rec,
        "new-root",
        "OtherShow",
        true,
        &[(
            make_node("x1", "drv-b", "new-root", "ep01.mkv", false, "md5-ep1", 5000),
            "ep01.mkv".to_string()
        )]
    ));
    // Case-insensitive name match + MD5 match succeeds.
    assert!(fingerprint_matches_incoming(
        &rec,
        "new-root",
        "myshow",
        true,
        &[(
            make_node("x1", "drv-b", "new-root", "ep01.mkv", false, "md5-ep1", 1),
            "ep01.mkv".to_string()
        )]
    ));
    // Case-insensitive name match + (rel_path, size) >= 50% overlap succeeds without MD5.
    assert!(fingerprint_matches_incoming(
        &rec,
        "new-root",
        "MYSHOW",
        true,
        &[
            (
                make_node("x1", "drv-b", "new-root", "ep02.mkv", false, "", 6000),
                "ep02.mkv".to_string()
            ),
            (
                make_node("x2", "drv-b", "new-root", "ep99.mkv", false, "", 9999),
                "ep99.mkv".to_string()
            ),
        ]
    ));
}

#[test]
fn test_match_cloud_path_to_task_precedence_and_enabled_filter() {
    let tmp = TempDir::new().unwrap();
    let drive = make_drive("drv-1", "Media");

    let t_broad = make_task(
        "t-broad",
        "Broad",
        "drv-1",
        "/Media",
        &tmp.path().join("broad"),
        StrmMode::Local,
    );
    let mut t_specific_disabled = make_task(
        "t-spec-off",
        "Specific Disabled",
        "drv-1",
        "/Media/Anime",
        &tmp.path().join("spec_off"),
        StrmMode::Local,
    );
    t_specific_disabled.enabled = false;
    let t_specific_enabled = make_task(
        "t-spec-on",
        "Specific Enabled",
        "drv-1",
        "/Media/Anime",
        &tmp.path().join("spec_on"),
        StrmMode::Local,
    );

    // Longest prefix wins, and ties prefer enabled over disabled.
    let tasks = vec![
        t_broad.clone(),
        t_specific_disabled.clone(),
        t_specific_enabled,
    ];
    let matched = match_cloud_path_to_task(&drive, &tasks, "/Media/Anime/Show1", false).unwrap();
    assert_eq!(matched.task.id, "t-spec-on");

    // With enabled_only = true, disabled specific task is ignored in favor of enabled broad task.
    let tasks_only_disabled_spec = vec![t_broad, t_specific_disabled];
    let matched_enabled = match_cloud_path_to_task(
        &drive,
        &tasks_only_disabled_spec,
        "/Media/Anime/Show1",
        true,
    )
    .unwrap();
    assert_eq!(matched_enabled.task.id, "t-broad");
}

#[tokio::test]
async fn test_execute_fm_and_incremental_guard_conditions() {
    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;

    // Disabled opts or empty moved_items short-circuit cleanly.
    let disabled_summary = execute_fm_move_migration(
        &coord,
        "drv-1",
        "drv-2",
        &FmMoveMigrationOpts {
            enabled: false,
            ..Default::default()
        },
        &[CloudMovedItem {
            file_id: "f1".to_string(),
            item_name: "Show".to_string(),
            is_dir: true,
            src_cloud_path: "/D1/Show".to_string(),
            dst_cloud_path: "/D2/Show".to_string(),
        }],
    )
    .await
    .unwrap();
    assert!(!disabled_summary.enabled);
    assert_eq!(disabled_summary.moved_meta_files, 0);

    // Enabled with unresolved paths emits a warning and skips cleanly.
    let warn_summary = execute_fm_move_migration(
        &coord,
        "drv-unknown",
        "drv-unknown-2",
        &FmMoveMigrationOpts {
            enabled: true,
            refresh_emby: false,
            refresh_rclone: false,
            ..Default::default()
        },
        &[CloudMovedItem {
            file_id: "f1".to_string(),
            item_name: "UnmappedShow".to_string(),
            is_dir: true,
            src_cloud_path: "/Unknown/UnmappedShow".to_string(),
            dst_cloud_path: "/Unknown2/UnmappedShow".to_string(),
        }],
    )
    .await
    .unwrap();
    assert_eq!(warn_summary.warnings.len(), 1);
    assert!(warn_summary.warnings[0].contains("UnmappedShow"));

    // Incremental reconcile returns empty when dry_run = true or auto_migrate is disabled.
    let drv = make_drive("drv-1", "Drive1");
    let mut cfg = coord.db.load_config().unwrap();
    let change = ResolvedCloudChange {
        file_id: "f-move".to_string(),
        is_dir: true,
        old_path: Some("/Drive1/A/Show".to_string()),
        new_path: Some("/Drive1/B/Show".to_string()),
        old_parent_id: "p1".to_string(),
        old_name: "Show".to_string(),
        old_md5: String::new(),
        old_size: 0,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let dry = reconcile_incremental_moves_before_plan(
        &coord,
        &cfg,
        &drv,
        std::slice::from_ref(&change),
        &IncrementalApplySnapshot::default(),
        true,
        None,
    )
    .await
    .unwrap();
    assert_eq!(dry.migrated_count, 0);

    cfg.strm_defaults.auto_migrate_cross_task_moves = false;
    let disabled_inc = reconcile_incremental_moves_before_plan(
        &coord,
        &cfg,
        &drv,
        std::slice::from_ref(&change),
        &IncrementalApplySnapshot::default(),
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(disabled_inc.migrated_count, 0);

    // stash_incremental_removed_changes returns 0 when auto_migrate is disabled or no other drive task exists.
    let stashed_disabled = stash_incremental_removed_changes(
        &coord,
        &cfg,
        &drv,
        &[],
        &HashSet::new(),
        std::slice::from_ref(&change),
        &IncrementalApplySnapshot::default(),
        &MigratedChangeSet::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(stashed_disabled, 0);

    cfg.strm_defaults.auto_migrate_cross_task_moves = true;
    let stashed_no_other = stash_incremental_removed_changes(
        &coord,
        &cfg,
        &drv,
        &[],
        &HashSet::new(),
        &[change],
        &IncrementalApplySnapshot::default(),
        &MigratedChangeSet::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(stashed_no_other, 0);
}

#[tokio::test]
async fn test_stash_removed_honors_cancellation_and_ttl_clamping() {
    let mut cfg = AppConfig::default();
    cfg.strm_defaults.cross_drive_stash_ttl_minutes = 0;
    assert_eq!(super::stash::stash_ttl_secs(&cfg), 60);
    cfg.strm_defaults.cross_drive_stash_ttl_minutes = 999;
    assert_eq!(super::stash::stash_ttl_secs(&cfg), 120 * 60);

    let tmp = TempDir::new().unwrap();
    let coord = setup_test_coord(&tmp).await;
    let drv_a = make_drive("drv-cancel-a", "DriveA");
    let other_task = SyncTask {
        id: "task-other-drive".into(),
        drive_id: "drv-cancel-b".into(),
        enabled: true,
        ..Default::default()
    };
    coord.db.upsert_task(&other_task).await.unwrap();

    cfg.strm_defaults.auto_migrate_cross_task_moves = true;
    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();

    let change = ResolvedCloudChange {
        file_id: "f-cancel".into(),
        is_dir: false,
        old_path: Some("Movies/Film.mkv".into()),
        new_path: None,
        old_parent_id: "p1".into(),
        old_name: "Film.mkv".into(),
        old_md5: String::new(),
        old_size: 1024,
        new_node: None,
        deleted_subtree_files: 0,
    };

    let stashed = stash_incremental_removed_changes(
        &coord,
        &cfg,
        &drv_a,
        &[],
        &HashSet::new(),
        &[change],
        &IncrementalApplySnapshot::default(),
        &MigratedChangeSet::default(),
        Some(&ctrl),
    )
    .await
    .unwrap();
    assert_eq!(stashed, 0);
}
