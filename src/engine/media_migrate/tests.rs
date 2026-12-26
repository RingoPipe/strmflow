use super::fs_move::{
    count_local_media_for_item, move_local_folder_tree, move_single_video_paired_local_files,
};
use super::strm_rewrite::rewrite_single_strm_content;
use super::*;
use crate::db::Database;
use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{CloudLinkType, CloudNode, DriveRecord, StrmMode, SyncTask};
use std::collections::{HashMap, HashSet};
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
        LocalMoveConflictPolicy::SkipExisting,
        NonTaskStrmMode::RewritePrefix,
        "/old",
        "/new",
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
        LocalMoveConflictPolicy::Overwrite,
        NonTaskStrmMode::RewritePrefix,
        "/airing",
        "/archive",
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
    let _unused: HashMap<String, String> = HashMap::new();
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
