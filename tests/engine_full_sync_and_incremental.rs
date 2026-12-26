#[allow(clippy::type_complexity)]
mod common;

use axum::{
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use chrono::Utc;
use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::{
    renew_expiring_watch_channels, should_renew_watch_channel, JobControl, SyncCoordinator,
    WATCH_RENEW_WINDOW_MS,
};
use strmflow::gdrive::{GoogleDriveHub, PoolErrorKind};
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metadata::compute_file_md5;
use strmflow::models::{
    AccountDriveRole, AccountPool, CloudNode, DriveRecord, DuplicateStrmPolicy, GoogleAccount,
    GoogleAuthType, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy,
    PoolScheduleStrategy, SyncTriggerMode,
};
use tempfile::TempDir;

/// Shared gate so tests run in parallel by default (`.read()`) while tests that
/// measure process-wide Prometheus SQLite reader-wait deltas acquire `.write()`
/// to avoid cross-test metric noise.
static SQLITE_METRICS_TEST_GATE: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn make_folder_node(id: &str, drive_id: &str, parent_id: &str, name: &str) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: "application/vnd.google-apps.folder".to_string(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn make_file_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    mime_type: &str,
    size: i64,
    md5: &str,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: mime_type.to_string(),
        is_dir: false,
        size,
        md5_checksum: md5.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

// ============================================================================
// 1. Full Sync (FullTree): STRM generation, filtering, metadata download,
//    stale STRM cleanup, and dry-run isolation
// ============================================================================

#[tokio::test]
async fn test_full_tree_sync_filtering_stale_cleanup_and_dry_run_isolation() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_full", "acc1", "tok_full_1").await;
    let mut task = h
        .seed_task("task_full", "drv_full", "/MediaDrive/Movies")
        .await;
    task.strm_exts = ".mkv,.mp4,.m2ts".to_string();
    task.cloud_base_url = "http://127.0.0.1:5244".to_string();
    task.min_video_size_mb = 50;
    task.exclude_keywords = "sample;trailer".to_string();
    task.skip_bdmv_fragments = true;
    task.download_missing_meta = true;
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.meta_exts = ".nfo,.srt".to_string();
    task.enable_paired_orphan_gc = true;
    task.clean_empty_folders = true;
    h.db.upsert_task(&task).await.unwrap();

    // Seed drive tree with valid media, filtered items, and metadata.
    let nodes = [
        make_folder_node("fld_movies", "drv_full", "drv_full", "Movies"),
        make_folder_node("fld_bdmv", "drv_full", "fld_movies", "BDMV"),
        make_folder_node("fld_stream", "drv_full", "fld_bdmv", "STREAM"),
        // Valid 200 MB movie -> should produce STRM
        make_file_node(
            "vid_valid",
            "drv_full",
            "fld_movies",
            "Inception.mkv",
            "video/x-matroska",
            200 * 1024 * 1024,
            "md5_valid",
        ),
        // Below min_video_size_mb (1 MB < 50 MB) -> filtered out
        make_file_node(
            "vid_small",
            "drv_full",
            "fld_movies",
            "TinyClip.mkv",
            "video/x-matroska",
            1024 * 1024,
            "md5_small",
        ),
        // Excluded by keyword ("sample") -> filtered out
        make_file_node(
            "vid_sample",
            "drv_full",
            "fld_movies",
            "Inception_Sample.mkv",
            "video/x-matroska",
            200 * 1024 * 1024,
            "md5_sample",
        ),
        // BDMV fragment -> filtered out when skip_bdmv_fragments = true
        make_file_node(
            "vid_bdmv",
            "drv_full",
            "fld_stream",
            "00001.m2ts",
            "video/mp2t",
            200 * 1024 * 1024,
            "md5_bdmv",
        ),
        // Unrelated non-media/non-metadata file -> ignored
        make_file_node(
            "txt_readme",
            "drv_full",
            "fld_movies",
            "readme.txt",
            "text/plain",
            128,
            "md5_txt",
        ),
        // Metadata file -> downloaded when download_missing_meta = true
        make_file_node(
            "meta_nfo",
            "drv_full",
            "fld_movies",
            "Inception.nfo",
            "application/xml",
            64,
            "md5_nfo",
        ),
    ];
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();
    h.mock.set_file_by_id(
        "meta_nfo",
        MockResponse::ok(json!({ "movie": "Inception", "year": 2010 })),
    );

    // Pre-populate a stale STRM and paired NFO on disk.
    let orphan_strm = h.strm_dir.join("OrphanMovie.strm");
    let orphan_nfo = h.strm_dir.join("OrphanMovie.nfo");
    std::fs::write(
        &orphan_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/OrphanMovie.mkv",
    )
    .unwrap();
    std::fs::write(&orphan_nfo, "<movie><title>Orphan</title></movie>").unwrap();

    // --- Phase 1: Dry-Run must compute stats without any filesystem or task-history mutation ---
    let dry_stats = h
        .coord
        .run_task_full_sync("task_full", SyncTriggerMode::FullTree, false, true)
        .await
        .expect("dry-run full tree sync should succeed");

    assert!(dry_stats.dry_run);
    assert_eq!(
        dry_stats.strm_created, 1,
        "only Inception.mkv passes filters"
    );
    assert_eq!(
        dry_stats.strm_deleted, 1,
        "OrphanMovie.strm planned for deletion"
    );
    assert_eq!(
        dry_stats.meta_downloaded, 1,
        "Inception.nfo planned for download"
    );
    assert!(
        !h.strm_dir.join("Inception.strm").exists(),
        "dry-run must NOT create Inception.strm"
    );
    assert!(
        !h.strm_dir.join("Inception.nfo").exists(),
        "dry-run must NOT download Inception.nfo"
    );
    assert!(
        orphan_strm.exists(),
        "dry-run must NOT delete OrphanMovie.strm"
    );
    assert!(
        orphan_nfo.exists(),
        "dry-run must NOT delete OrphanMovie.nfo"
    );
    let task_after_dry = h.db.get_task("task_full").await.unwrap().unwrap();
    assert!(
        task_after_dry.last_run_at.is_none(),
        "dry-run must NOT persist task last_run_at"
    );

    // --- Phase 2: Real FullTree Sync ---
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_full_1",
        "changes": []
    })));
    let real_stats = h
        .coord
        .run_task_full_sync("task_full", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("real full tree sync should succeed");

    assert!(!real_stats.dry_run);
    assert_eq!(real_stats.strm_created, 1);
    assert_eq!(real_stats.strm_deleted, 1);
    assert_eq!(real_stats.meta_downloaded, 1);
    assert!(real_stats.meta_deleted_or_gc >= 1);
    assert!(
        real_stats.errors.is_empty(),
        "unexpected errors: {:?}",
        real_stats.errors
    );

    let valid_strm = h.strm_dir.join("Inception.strm");
    assert!(valid_strm.exists(), "Inception.strm must be created");
    let strm_body = std::fs::read_to_string(&valid_strm).unwrap();
    assert_eq!(
        strm_body.trim(),
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Inception.mkv"
    );
    assert!(
        h.strm_dir.join("Inception.nfo").exists(),
        "Inception.nfo must be downloaded"
    );

    // Filtered files must not exist on disk.
    assert!(!h.strm_dir.join("TinyClip.strm").exists());
    assert!(!h.strm_dir.join("Inception_Sample.strm").exists());
    assert!(!h
        .strm_dir
        .join("BDMV")
        .join("STREAM")
        .join("00001.strm")
        .exists());
    assert!(!h.strm_dir.join("readme.txt").exists());

    // Stale STRM and its paired NFO must be cleaned up.
    assert!(!orphan_strm.exists(), "OrphanMovie.strm must be deleted");
    assert!(
        !orphan_nfo.exists(),
        "paired OrphanMovie.nfo must be garbage-collected"
    );

    let task_after_real = h.db.get_task("task_full").await.unwrap().unwrap();
    assert!(task_after_real.last_run_at.is_some());

    // --- Phase 3: Re-running full sync is idempotent ---
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_full_1",
        "changes": []
    })));
    let rerun_stats = h
        .coord
        .run_task_full_sync("task_full", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("idempotent full tree sync should succeed");
    assert_eq!(rerun_stats.strm_created, 0);
    assert_eq!(rerun_stats.strm_deleted, 0);
}

// ============================================================================
// 2. Full Sync (FullLocal): local mount filtering, stale cleanup & dry-run
// ============================================================================

#[tokio::test]
async fn test_full_local_sync_filtering_stale_cleanup_and_dry_run_isolation() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    let mount_tmp = tempfile::TempDir::new().unwrap();
    let mount_dir = mount_tmp.path().join("local_mount");
    std::fs::create_dir_all(mount_dir.join("Drama")).unwrap();

    // Create source files on local mount:
    // - Valid video (2 MB when min_video_size_mb = 1)
    // - Small video (100 bytes < 1 MB -> filtered)
    // - Excluded keyword video (2 MB with "trailer" -> filtered)
    // - Metadata (.nfo)
    std::fs::write(
        mount_dir.join("Drama").join("Show.mkv"),
        vec![0u8; 2 * 1024 * 1024],
    )
    .unwrap();
    std::fs::write(mount_dir.join("Drama").join("Tiny.mkv"), [0u8; 100]).unwrap();
    std::fs::write(
        mount_dir.join("Drama").join("Show_Trailer.mkv"),
        vec![0u8; 2 * 1024 * 1024],
    )
    .unwrap();
    std::fs::write(
        mount_dir.join("Drama").join("Show.nfo"),
        "<tvshow><title>Show</title></tvshow>",
    )
    .unwrap();

    // Seed stale STRM in output directory.
    let stale_strm = h.strm_dir.join("OldShow.strm");
    std::fs::write(&stale_strm, "/stale/OldShow.mkv").unwrap();

    let mut task = h.seed_task("task_local", "", "").await;
    task.local_mount_root = mount_dir.to_string_lossy().to_string();
    task.min_video_size_mb = 1;
    task.exclude_keywords = "trailer".to_string();
    task.download_missing_meta = true;
    task.meta_exts = ".nfo".to_string();
    h.db.upsert_task(&task).await.unwrap();

    // Dry-run: no filesystem mutations.
    let dry = h
        .coord
        .run_task_full_sync("task_local", SyncTriggerMode::FullLocal, false, true)
        .await
        .expect("dry-run FullLocal should succeed");
    assert!(dry.dry_run);
    assert_eq!(dry.strm_created, 1);
    assert_eq!(dry.strm_deleted, 1);
    assert_eq!(dry.meta_downloaded, 1);
    assert!(!h.strm_dir.join("Drama").join("Show.strm").exists());
    assert!(!h.strm_dir.join("Drama").join("Show.nfo").exists());
    assert!(stale_strm.exists(), "dry-run must not remove stale STRM");

    // Real run: creates Show.strm, copies Show.nfo, deletes OldShow.strm.
    let real = h
        .coord
        .run_task_full_sync("task_local", SyncTriggerMode::FullLocal, false, false)
        .await
        .expect("real FullLocal should succeed");
    assert_eq!(real.strm_created, 1);
    assert_eq!(real.strm_deleted, 1);
    assert_eq!(real.meta_downloaded, 1);
    assert!(h.strm_dir.join("Drama").join("Show.strm").exists());
    assert!(h.strm_dir.join("Drama").join("Show.nfo").exists());
    assert!(!h.strm_dir.join("Drama").join("Tiny.strm").exists());
    assert!(!h.strm_dir.join("Drama").join("Show_Trailer.strm").exists());
    assert!(!stale_strm.exists());
}

// ============================================================================
// 3. Incremental Sync: create, rename, move across folders, and delete
// ============================================================================

#[tokio::test]
async fn test_incremental_create_rename_cross_folder_move_and_delete() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_inc", "acc1", "tok_0").await;
    let mut task = h
        .seed_task("task_inc", "drv_inc", "/MediaDrive/Library")
        .await;
    task.cloud_base_url = "http://127.0.0.1:5244".to_string();
    h.db.upsert_task(&task).await.unwrap();

    // Initial tree: /MediaDrive/Library/{Inbox, Archive} with Inbox/Initial.mkv
    let init_nodes = [
        make_folder_node("fld_lib", "drv_inc", "drv_inc", "Library"),
        make_folder_node("fld_inbox", "drv_inc", "fld_lib", "Inbox"),
        make_folder_node("fld_archive", "drv_inc", "fld_lib", "Archive"),
        make_file_node(
            "vid_init",
            "drv_inc",
            "fld_inbox",
            "Initial.mkv",
            "video/x-matroska",
            4096,
            "md5_init",
        ),
    ];
    h.db.replace_drive_tree(&drv, &init_nodes).await.unwrap();

    std::fs::create_dir_all(h.strm_dir.join("Inbox")).unwrap();
    let initial_strm = h.strm_dir.join("Inbox").join("Initial.strm");
    std::fs::write(
        &initial_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Library/Inbox/Initial.mkv",
    )
    .unwrap();

    // Batch 1: Create a new file in Inbox.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_1",
        "changes": [
            {
                "fileId": "vid_new",
                "removed": false,
                "file": drive_video_json("vid_new", "fld_inbox", "Episode01.mkv", 8192)
            }
        ]
    })));
    let res1 = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("batch 1 create should succeed");
    assert_eq!(res1.len(), 1);
    assert_eq!(res1[0].strm_created, 1);
    let ep1_strm = h.strm_dir.join("Inbox").join("Episode01.strm");
    assert!(ep1_strm.exists());
    assert_eq!(
        std::fs::read_to_string(&ep1_strm).unwrap().trim(),
        "http://127.0.0.1:5244/d/MediaDrive/Library/Inbox/Episode01.mkv"
    );

    // Batch 2: Rename Initial.mkv -> Initial_v2.mkv within Inbox.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_2",
        "changes": [
            {
                "fileId": "vid_init",
                "removed": false,
                "file": drive_video_json("vid_init", "fld_inbox", "Initial_v2.mkv", 4096)
            }
        ]
    })));
    let res2 = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("batch 2 rename should succeed");
    assert_eq!(res2[0].strm_created, 1);
    assert_eq!(res2[0].strm_deleted, 1);
    assert!(!initial_strm.exists(), "old Initial.strm must be removed");
    let v2_inbox_strm = h.strm_dir.join("Inbox").join("Initial_v2.strm");
    assert!(v2_inbox_strm.exists(), "renamed Initial_v2.strm must exist");

    // Batch 3: Move Initial_v2.mkv across folders from Inbox -> Archive (and rename to Final.mkv).
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_3",
        "changes": [
            {
                "fileId": "vid_init",
                "removed": false,
                "file": drive_video_json("vid_init", "fld_archive", "Final.mkv", 4096)
            }
        ]
    })));
    let res3 = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("batch 3 cross-folder move should succeed");
    assert_eq!(res3[0].strm_created, 1);
    assert_eq!(res3[0].strm_deleted, 1);
    assert!(
        !v2_inbox_strm.exists(),
        "Inbox/Initial_v2.strm must be removed on move"
    );
    let final_archive_strm = h.strm_dir.join("Archive").join("Final.strm");
    assert!(
        final_archive_strm.exists(),
        "Archive/Final.strm must be created on move"
    );
    assert_eq!(
        std::fs::read_to_string(&final_archive_strm).unwrap().trim(),
        "http://127.0.0.1:5244/d/MediaDrive/Library/Archive/Final.mkv"
    );

    // Batch 4: Delete Episode01.mkv from Inbox -> removes STRM and cleans empty Inbox folder.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_4",
        "changes": [
            {
                "fileId": "vid_new",
                "removed": true
            }
        ]
    })));
    let res4 = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("batch 4 delete should succeed");
    assert_eq!(res4[0].strm_deleted, 1);
    assert!(!ep1_strm.exists(), "Episode01.strm must be deleted");
    assert!(
        !h.strm_dir.join("Inbox").exists(),
        "empty Inbox folder should be cleaned when clean_empty_folders = true"
    );
    assert!(
        final_archive_strm.exists(),
        "Archive/Final.strm must remain intact"
    );

    let drv_after = h.db.get_drive("drv_inc").await.unwrap().unwrap();
    assert_eq!(drv_after.start_page_token, "tok_4");
}

// ============================================================================
// 4. Incremental Guarded Delete: circuit breaker approval threshold & execution
// ============================================================================

#[tokio::test]
async fn test_incremental_guarded_delete_approval_threshold_and_execution() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_guard", "acc1", "tok_g0").await;
    let mut task = h
        .seed_task("task_guard", "drv_guard", "/MediaDrive/Shows")
        .await;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.5;
    h.db.upsert_task(&task).await.unwrap();

    let mut nodes = vec![make_folder_node(
        "fld_shows",
        "drv_guard",
        "drv_guard",
        "Shows",
    )];
    for i in 1..=5 {
        let id = format!("ep_{}", i);
        let name = format!("Ep0{}.mkv", i);
        nodes.push(make_file_node(
            &id,
            "drv_guard",
            "fld_shows",
            &name,
            "video/x-matroska",
            1024,
            &format!("md5_{}", i),
        ));
        std::fs::write(
            h.strm_dir.join(format!("Ep0{}.strm", i)),
            format!("http://127.0.0.1:5244/d/MediaDrive/Shows/{}", name),
        )
        .unwrap();
    }
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();

    // Case A: Delete 1 file (net_deletes = 1 <= max_delete_count 2) -> allowed immediately.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_g1",
        "changes": [
            { "fileId": "ep_1", "removed": true }
        ]
    })));
    let res_a = h
        .coord
        .run_drive_incremental_sync("drv_guard", "ManualIncremental", false)
        .await
        .expect("below-threshold delete should succeed");
    assert!(!res_a[0].circuit_breaker_triggered);
    assert_eq!(res_a[0].strm_deleted, 1);
    assert!(!h.strm_dir.join("Ep01.strm").exists());

    // Case B: Balanced rename of 3 files (planned_deletes = 3, planned_creates = 3, net = 0)
    // must NOT trip the circuit breaker.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_g2",
        "changes": [
            {
                "fileId": "ep_2",
                "removed": false,
                "file": drive_video_json("ep_2", "fld_shows", "Ep02_Remux.mkv", 1024)
            },
            {
                "fileId": "ep_3",
                "removed": false,
                "file": drive_video_json("ep_3", "fld_shows", "Ep03_Remux.mkv", 1024)
            },
            {
                "fileId": "ep_4",
                "removed": false,
                "file": drive_video_json("ep_4", "fld_shows", "Ep04_Remux.mkv", 1024)
            }
        ]
    })));
    let res_b = h
        .coord
        .run_drive_incremental_sync("drv_guard", "ManualIncremental", false)
        .await
        .expect("balanced rename batch should not trip circuit breaker");
    assert!(!res_b[0].circuit_breaker_triggered);
    assert_eq!(res_b[0].strm_created, 3);
    assert_eq!(res_b[0].strm_deleted, 3);
    assert!(h.strm_dir.join("Ep02_Remux.strm").exists());
    assert!(h.strm_dir.join("Ep03_Remux.strm").exists());
    assert!(h.strm_dir.join("Ep04_Remux.strm").exists());

    // Case C: Bulk delete 3 files (net_deletes = 3 > max_delete_count 2) -> trips circuit breaker!
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_g3",
        "changes": [
            { "fileId": "ep_2", "removed": true },
            { "fileId": "ep_3", "removed": true },
            { "fileId": "ep_4", "removed": true }
        ]
    })));
    let res_c = h
        .coord
        .run_drive_incremental_sync("drv_guard", "ManualIncremental", false)
        .await
        .expect("guarded delete batch should return approval pending stats");
    assert!(
        res_c[0].circuit_breaker_triggered,
        "net_deletes=3 > max_delete_count=2 must trip circuit breaker"
    );
    let batch_id = res_c[0]
        .pending_approval_id
        .clone()
        .expect("pending_approval_id must be set");

    // All 3 STRM files must still exist on disk until explicitly approved.
    assert!(h.strm_dir.join("Ep02_Remux.strm").exists());
    assert!(h.strm_dir.join("Ep03_Remux.strm").exists());
    assert!(h.strm_dir.join("Ep04_Remux.strm").exists());
    assert!(h.strm_dir.join("Ep05.strm").exists());

    let pending =
        h.db.get_pending_approval(&batch_id)
            .await
            .unwrap()
            .expect("pending approval batch must be persisted");
    assert_eq!(pending.delete_strm_paths.len(), 3);

    // Approve the pending batch -> executes deferred deletions and clears batch from DB.
    let approved_stats = h
        .coord
        .approve_pending_batch(&batch_id)
        .await
        .expect("approve_pending_batch should succeed");
    assert_eq!(approved_stats.strm_deleted, 3);
    assert!(!h.strm_dir.join("Ep02_Remux.strm").exists());
    assert!(!h.strm_dir.join("Ep03_Remux.strm").exists());
    assert!(!h.strm_dir.join("Ep04_Remux.strm").exists());
    assert!(
        h.strm_dir.join("Ep05.strm").exists(),
        "untargeted Ep05.strm must remain untouched"
    );
    assert!(
        h.db.get_pending_approval(&batch_id)
            .await
            .unwrap()
            .is_none(),
        "approved batch must be removed from pending approvals"
    );
}

// ============================================================================
// 5. Tree Pull: multi-page pagination & transient/hard error recovery
// ============================================================================

#[tokio::test]
async fn test_tree_pull_multipage_pagination_and_error_recovery() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    h.seed_drive("drv_pull", "acc1", "").await;

    // Script 3-page full tree pull where page 2 hits a transient 503 before recovering with 200.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_pull_v1"
    })));
    // Page 1
    h.mock.push_files(MockResponse::ok(json!({
        "nextPageToken": "pg_2",
        "files": [
            drive_folder_json("fld_root_movies", "drv_pull", "Movies"),
            drive_video_json("vid_p1", "fld_root_movies", "Page1.mkv", 1000)
        ]
    })));
    // Page 2 attempt 1: transient 503 Service Unavailable -> automatic retry
    h.mock.push_files(MockResponse::err(
        StatusCode::SERVICE_UNAVAILABLE,
        json!({ "error": { "code": 503, "message": "Backend Error" } }),
    ));
    // Page 2 attempt 2: succeeds with nextPageToken pg_3
    h.mock.push_files(MockResponse::ok(json!({
        "nextPageToken": "pg_3",
        "files": [
            drive_video_json("vid_p2", "fld_root_movies", "Page2.mkv", 2000)
        ]
    })));
    // Page 3: final page (no nextPageToken)
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_video_json("vid_p3", "fld_root_movies", "Page3.mkv", 3000)
        ]
    })));
    // Window delta catch-up after listing
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_pull_v1",
        "changes": []
    })));

    let drv = h
        .coord
        .pull_drive_full_tree("drv_pull")
        .await
        .expect("multi-page tree pull should recover from transient 503");

    assert_eq!(drv.start_page_token, "tok_pull_v1");
    assert_eq!(
        h.mock.count_requests("/drive/v3/files"),
        4,
        "expected 3 pages + 1 transient retry on page 2"
    );

    let nodes = h.db.list_all_drive_nodes("drv_pull").await.unwrap();
    let ids: HashSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
    assert!(ids.contains("fld_root_movies"));
    assert!(ids.contains("vid_p1"));
    assert!(ids.contains("vid_p2"));
    assert!(ids.contains("vid_p3"));

    // Hard error (404 Not Found) on a subsequent tree pull must fail loudly without corrupting
    // the previously committed tree or start_page_token.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_pull_v2_aborted"
    })));
    h.mock.push_files(MockResponse::err(
        StatusCode::NOT_FOUND,
        json!({ "error": { "code": 404, "message": "Team drive not found" } }),
    ));

    let err = h
        .coord
        .pull_drive_full_tree("drv_pull")
        .await
        .expect_err("hard 404 during tree pull must return error");
    assert!(
        err.to_string().contains("404"),
        "error should mention 404, got: {}",
        err
    );

    let drv_preserved = h.db.get_drive("drv_pull").await.unwrap().unwrap();
    assert_eq!(
        drv_preserved.start_page_token, "tok_pull_v1",
        "hard error must preserve prior start_page_token"
    );
    let nodes_preserved = h.db.list_all_drive_nodes("drv_pull").await.unwrap();
    assert_eq!(
        nodes_preserved.len(),
        nodes.len(),
        "hard error must preserve prior committed directory tree"
    );
}

// ============================================================================
// 6. Account Pool Resolution (`engine/pool.rs`): healthy vs cooled-down vs
//    disabled accounts, failover routing, and write-role filtering
// ============================================================================

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Default)]
struct PoolAuthMockState {
    seen_bearers: Mutex<Vec<String>>,
    rate_limit_bearer: Mutex<Option<String>>,
}

async fn handle_pool_media_download(
    State(state): State<Arc<PoolAuthMockState>>,
    AxumPath(_id): AxumPath<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let bearer = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_string();
    state.seen_bearers.lock().push(bearer.clone());

    if state.rate_limit_bearer.lock().as_deref() == Some(bearer.as_str()) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": { "code": 429, "message": "rateLimitExceeded" } }).to_string(),
        );
    }
    (StatusCode::OK, format!("payload-from-{}", bearer))
}

#[tokio::test]
async fn test_account_pool_resolution_healthy_cooled_down_disabled_and_write_roles() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let mock_state = Arc::new(PoolAuthMockState::default());
    let app = Router::new()
        .route("/drive/v3/files/:id", get(handle_pool_media_download))
        .with_state(mock_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(&temp_dir.path().join("pool_test.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord =
        SyncCoordinator::new(db.clone(), gdrive.clone(), dispatcher).with_disk_logging_disabled();

    let make_acc = |id: &str, enabled: bool, read_only_lock: bool| GoogleAccount {
        id: id.to_string(),
        name: format!("Acc-{}", id),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".to_string(),
        client_secret: "csec".to_string(),
        refresh_token: "rtok".to_string(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: Some(200.0),
        enabled,
        read_only_lock,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true, true);
    let acc_disabled = make_acc("acc_disabled", false, false);
    let acc_cooling = make_acc("acc_cooling", true, false);
    let acc_healthy = make_acc("acc_healthy", true, false);
    for a in [&acc_primary, &acc_disabled, &acc_cooling, &acc_healthy] {
        db.upsert_account(a).await.unwrap();
        gdrive
            .auth()
            .seed_access_token(&a.id, &format!("tok_{}", a.id));
    }

    // Create pool with duplicate IDs, a disabled member, and out-of-range concurrency/cooldown
    // to verify deduplication and clamping.
    let pool = AccountPool {
        id: "pool_main".to_string(),
        name: "MainPool".to_string(),
        description: String::new(),
        account_ids: vec![
            "acc_disabled".to_string(),
            "acc_cooling".to_string(),
            "acc_cooling".to_string(),
            "acc_healthy".to_string(),
        ],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 99,
        cooldown_base_secs: 1,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let mut drv = DriveRecord {
        drive_id: "drv_pool".to_string(),
        account_id: "acc_primary".to_string(),
        watch_account_id: String::new(),
        pool_id: "pool_main".to_string(),
        pull_concurrency_mode: "manual".to_string(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "PoolDrive".to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_p0".to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drv).await.unwrap();

    // 1. Read pool resolution filters disabled accounts, deduplicates IDs, and clamps limits.
    let (read_accts, pool_key, strategy, max_conc, cooldown_base) =
        coord.resolve_drive_read_pool(&drv, &acc_primary).await;
    let resolved_ids: Vec<&str> = read_accts.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(resolved_ids, vec!["acc_cooling", "acc_healthy"]);
    assert_eq!(pool_key, "pool_main");
    assert_eq!(strategy, PoolScheduleStrategy::Failover);
    assert_eq!(max_conc, 16, "max_concurrency must clamp to 16");
    assert_eq!(cooldown_base, 5, "cooldown_base_secs must floor at 5");

    // 2. Put acc_cooling into rate-limit cooldown -> select_from_pool and download_cloud_file_bytes
    //    must skip acc_cooling and use acc_healthy.
    gdrive.pool().record_pool_error(
        "acc_cooling",
        "drv_pool",
        PoolErrorKind::RateLimited,
        30,
        "HTTP 429 rateLimitExceeded",
    );
    let picked = gdrive
        .pool()
        .select_from_pool(
            &pool_key,
            strategy,
            &read_accts,
            "drv_pool",
            &HashSet::new(),
            false,
        )
        .expect("should pick healthy account");
    assert_eq!(picked.id, "acc_healthy");

    let bytes = coord
        .download_cloud_file_bytes(&drv, &acc_primary, "file_123")
        .await
        .expect("pooled download should route to healthy account");
    assert_eq!(bytes, b"payload-from-tok_acc_healthy");
    assert_eq!(
        *mock_state.seen_bearers.lock(),
        vec!["tok_acc_healthy".to_string()],
        "cooled-down and disabled accounts must not be called"
    );

    // When acc_healthy returns 429 while acc_cooling is still in its 30s cooldown,
    // pooled download must not bypass acc_cooling's active cooldown.
    mock_state.seen_bearers.lock().clear();
    *mock_state.rate_limit_bearer.lock() = Some("tok_acc_healthy".to_string());
    let rl_err = coord
        .download_cloud_file_bytes(&drv, &acc_primary, "file_456")
        .await
        .expect_err("pooled download must not bypass active cooldown when all members are cooling");
    assert_eq!(
        strmflow::gdrive::classify_error(&rl_err.to_string()),
        PoolErrorKind::RateLimited
    );
    let seen = mock_state.seen_bearers.lock().clone();
    assert!(
        !seen.is_empty() && seen.iter().all(|b| b == "tok_acc_healthy"),
        "cooling account must not receive a request before its cooldown expires, got {:?}",
        seen
    );

    // 4. Pool fallback when all accounts in a pool are disabled.
    let disabled_pool = AccountPool {
        id: "pool_all_disabled".to_string(),
        name: "DisabledPool".to_string(),
        description: String::new(),
        account_ids: vec!["acc_disabled".to_string()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 10,
        created_at: Utc::now(),
    };
    db.upsert_pool(&disabled_pool).await.unwrap();
    drv.pool_id = "pool_all_disabled".to_string();
    let (fallback_accts, fallback_key, _, _, _) =
        coord.resolve_drive_read_pool(&drv, &acc_primary).await;
    assert_eq!(fallback_accts.len(), 1);
    assert_eq!(fallback_accts[0].id, "acc_primary");
    assert_eq!(fallback_key, "drive:drv_pool");

    // 5. Write pool resolution respects read_only_lock, cached Drive roles, and explicit_pool_id.
    drv.pool_id = "pool_main".to_string();
    // acc_cooling = contributor (can_upload = true, can_trash_move = false)
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_cooling".to_string(),
        drive_id: "drv_pool".to_string(),
        role: "contributor".to_string(),
        can_read: true,
        can_upload: true,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .await
    .unwrap();
    // acc_healthy = content_manager (can_upload = true, can_trash_move = true)
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_healthy".to_string(),
        drive_id: "drv_pool".to_string(),
        role: "content_manager".to_string(),
        can_read: true,
        can_upload: true,
        can_trash_move: true,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .await
    .unwrap();

    let (upload_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drv, &acc_primary, None, false)
        .await;
    let upload_ids: Vec<&str> = upload_accts.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(upload_ids, vec!["acc_cooling", "acc_healthy"]);

    let (trash_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drv, &acc_primary, None, true)
        .await;
    let trash_ids: Vec<&str> = trash_accts.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        trash_ids,
        vec!["acc_healthy"],
        "contributor without can_trash_move must be excluded when require_trash_move = true"
    );

    // Explicit pool with no writable members must return empty (no silent fallback to primary_acc).
    let (explicit_empty, _, _, _) = coord
        .resolve_drive_write_pool(&drv, &acc_primary, Some("pool_all_disabled"), false)
        .await;
    assert!(explicit_empty.is_empty());

    // Transient probe error role ("error") must not permanently block a writable account.
    let role_err = AccountDriveRole {
        account_id: "acc_healthy".to_string(),
        drive_id: "drv_pool".to_string(),
        role: "error".to_string(),
        can_read: false,
        can_upload: false,
        can_trash_move: false,
        error: "network timeout".to_string(),
        checked_at: Utc::now(),
    };
    assert!(SyncCoordinator::is_account_writable_for_drive(
        &acc_healthy,
        Some(&role_err),
        true
    ));
    assert!(!SyncCoordinator::is_account_writable_for_drive(
        &acc_primary,
        None,
        false
    ));
}

// ============================================================================
// 7. Job Lifecycle State Transitions (`engine/lifecycle.rs`)
// ============================================================================

#[tokio::test]
async fn test_job_lifecycle_state_transitions_and_shutdown_drain() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    assert!(!h.coord.has_active_work());

    // 1. Capability flags by job kind.
    let tree_guard = h
        .coord
        .begin_job("tree_pull", "drv_1", "MediaDrive", "全量拉取", "初始化");
    let task_guard = h
        .coord
        .begin_job("task_sync", "task_1", "MoviesTask", "全量同步", "扫描中");
    let inc_guard = h
        .coord
        .begin_job("drive_inc", "drv_1", "MediaDrive", "增量同步", "拉取变更");

    let tree_id = tree_guard.id().to_string();
    let task_id = task_guard.id().to_string();
    let inc_id = inc_guard.id().to_string();

    assert!(h.coord.has_active_work());
    assert!(h.coord.has_active_job("tree_pull", "drv_1"));
    assert!(h.coord.has_active_job("task_sync", "task_1"));

    let jobs = h.coord.list_active_jobs();
    assert_eq!(jobs.len(), 3);
    let tree_job = jobs.iter().find(|j| j.id == tree_id).unwrap();
    assert!(tree_job.can_pause && tree_job.can_cancel);
    assert_eq!(tree_job.state, "running");

    let task_job = jobs.iter().find(|j| j.id == task_id).unwrap();
    assert!(!task_job.can_pause && task_job.can_cancel);

    let inc_job = jobs.iter().find(|j| j.id == inc_id).unwrap();
    assert!(!inc_job.can_pause && inc_job.can_cancel);

    // 2. Progress updates while running.
    h.coord
        .update_job_progress(&tree_id, "已拉取 3 页", 300, Some(1000));
    let updated = h
        .coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == tree_id)
        .unwrap();
    assert_eq!(updated.phase, "已拉取 3 页");
    assert_eq!(updated.processed, 300);
    assert_eq!(updated.total, Some(1000));

    // 3. Pause -> Resume transitions on pausable job, and rejection on non-pausable job.
    assert!(
        h.coord.pause_job(&task_id).is_err(),
        "task_sync must reject pause_job"
    );
    h.coord
        .pause_job(&tree_id)
        .expect("tree_pull must support pause_job");
    assert!(tree_guard.control().is_paused());
    assert_eq!(
        h.coord
            .list_active_jobs()
            .into_iter()
            .find(|j| j.id == tree_id)
            .unwrap()
            .state,
        "paused"
    );

    h.coord
        .resume_job(&tree_id)
        .expect("tree_pull must support resume_job");
    assert!(!tree_guard.control().is_paused());
    assert_eq!(
        h.coord
            .list_active_jobs()
            .into_iter()
            .find(|j| j.id == tree_id)
            .unwrap()
            .state,
        "running"
    );

    // 4. Cancel transitions & guards.
    let non_cancel_guard =
        h.coord
            .begin_job("readonly_probe", "drv_1", "MediaDrive", "检查", "运行中");
    assert!(
        h.coord.cancel_job(non_cancel_guard.id()).is_err(),
        "non-cancellable job kind must reject cancel_job"
    );
    drop(non_cancel_guard);
    h.coord
        .cancel_job(&inc_id)
        .expect("drive_inc must support cancel_job");
    assert!(inc_guard.control().is_cancelled());
    h.coord
        .cancel_job(&tree_id)
        .expect("tree_pull must support cancel_job");
    assert!(tree_guard.control().is_cancelled());
    assert!(
        h.coord.pause_job(&tree_id).is_err(),
        "pause_job must fail while cancelling"
    );
    assert!(
        h.coord.resume_job(&tree_id).is_err(),
        "resume_job must fail while cancelling"
    );

    // update_job_progress must not overwrite phase once state == "cancelling".
    h.coord
        .update_job_progress(&tree_id, "should_not_overwrite_phase", 350, None);
    let cancelling_job = h
        .coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == tree_id)
        .unwrap();
    assert_eq!(cancelling_job.state, "cancelling");
    assert_eq!(cancelling_job.phase, "正在安全停止...");
    assert_eq!(cancelling_job.processed, 350);

    // 5. shutdown_drain times out if guards are still held, and cancels all active jobs.
    let drained_early = h.coord.shutdown_drain(Duration::from_millis(40)).await;
    assert!(
        !drained_early,
        "shutdown_drain must return false while guards remain alive"
    );
    assert!(task_guard.control().is_cancelled());
    assert!(inc_guard.control().is_cancelled());

    // Dropping guards removes active jobs and unblocks wait_for_drain.
    let coord_wait = h.coord.clone();
    let drain_waiter =
        tokio::spawn(async move { coord_wait.wait_for_drain(Duration::from_secs(2)).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(tree_guard);
    drop(task_guard);
    drop(inc_guard);

    let drained = drain_waiter.await.unwrap();
    assert!(drained, "wait_for_drain must succeed once all guards drop");
    assert!(!h.coord.has_active_work());
    assert!(h.coord.list_active_jobs().is_empty());
}

// ============================================================================
// 8. Watch Channel Expiration Boundary & Renewal Ordering (`engine/watch.rs`)
// ============================================================================

#[tokio::test]
async fn test_watch_channel_expiration_boundary_and_renewal_order() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let now_ms = Utc::now().timestamp() * 1000;

    // 1. Pure boundary checks on `should_renew_watch_channel`.
    let mut probe = h.seed_drive("drv_probe", "acc1", "tok_p").await;
    // Empty watch_channel_id -> false even if expired.
    probe.watch_expiration = Some(now_ms - 10_000);
    assert!(!should_renew_watch_channel(&probe, now_ms));

    // Non-empty channel ID but missing expiration -> false.
    probe.watch_channel_id = "ch_probe".to_string();
    probe.watch_expiration = None;
    assert!(!should_renew_watch_channel(&probe, now_ms));

    // Exact boundary (exp - now == WATCH_RENEW_WINDOW_MS) -> false (strict `<`).
    probe.watch_expiration = Some(now_ms + WATCH_RENEW_WINDOW_MS);
    assert!(!should_renew_watch_channel(&probe, now_ms));

    // 1 ms inside window -> true.
    probe.watch_expiration = Some(now_ms + WATCH_RENEW_WINDOW_MS - 1);
    assert!(should_renew_watch_channel(&probe, now_ms));

    // Already expired -> true.
    probe.watch_expiration = Some(now_ms - 1);
    assert!(should_renew_watch_channel(&probe, now_ms));

    // Reset probe drive so it does not interfere with pass tests below.
    probe.watch_channel_id.clear();
    probe.watch_expiration = None;
    h.db.upsert_drive(&probe).await.unwrap();

    // Seed three drives for `renew_expiring_watch_channels`:
    // - drv_expiring: expires in 1 hour (must renew)
    // - drv_fresh: expires in 48 hours (must skip)
    // - drv_fail: expires in 1 hour, mock /changes/watch returns 500 (must keep old channel & not stop)
    let mut drv_expiring = h.seed_drive("drv_expiring", "acc1", "tok_e").await;
    drv_expiring.watch_channel_id = "ch_old_expiring".to_string();
    drv_expiring.watch_resource_id = "res_old_expiring".to_string();
    drv_expiring.watch_expiration = Some(now_ms + 3_600 * 1000);
    h.db.upsert_drive(&drv_expiring).await.unwrap();

    let mut drv_fresh = h.seed_drive("drv_fresh", "acc1", "tok_f").await;
    drv_fresh.watch_channel_id = "ch_fresh".to_string();
    drv_fresh.watch_resource_id = "res_fresh".to_string();
    drv_fresh.watch_expiration = Some(now_ms + 48 * 3_600 * 1000);
    h.db.upsert_drive(&drv_fresh).await.unwrap();

    // 2. Non-HTTPS public_url must skip all renewals.
    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "http://insecure.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "wh_secret".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let skipped = renew_expiring_watch_channels(&h.coord).await;
    assert_eq!(skipped, 0);
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 0);

    // 3. HTTPS public_url: renews drv_expiring (register new BEFORE stopping old), skips drv_fresh.
    cfg.server.public_url = "https://strmflow.example.com".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let renewed_exp_ms = now_ms + 7 * 86_400 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_new_expiring",
        "expiration": renewed_exp_ms.to_string(),
    })));
    h.mock.push_stop(MockResponse::ok(json!({})));

    let renewed_count = renew_expiring_watch_channels(&h.coord).await;
    assert_eq!(renewed_count, 1);

    let reqs = h.mock.recorded_requests();
    let watch_idx = reqs
        .iter()
        .position(|r| r.path == "/drive/v3/changes/watch")
        .expect("must call /drive/v3/changes/watch");
    let stop_idx = reqs
        .iter()
        .position(|r| r.path == "/drive/v3/channels/stop")
        .expect("must call /drive/v3/channels/stop");
    assert!(
        watch_idx < stop_idx,
        "replacement watch channel must be registered BEFORE stopping the old channel"
    );
    assert_eq!(
        reqs[stop_idx].body.as_ref().and_then(|b| b["id"].as_str()),
        Some("ch_old_expiring")
    );

    let updated_exp = h.db.get_drive("drv_expiring").await.unwrap().unwrap();
    assert_ne!(updated_exp.watch_channel_id, "ch_old_expiring");
    assert_eq!(updated_exp.watch_resource_id, "res_new_expiring");
    assert_eq!(updated_exp.watch_expiration, Some(renewed_exp_ms));

    let untouched_fresh = h.db.get_drive("drv_fresh").await.unwrap().unwrap();
    assert_eq!(untouched_fresh.watch_channel_id, "ch_fresh");

    // 4. Failed watch registration must NOT stop old channel or mutate DB state.
    h.mock.clear_requests();
    let mut drv_fail = h.seed_drive("drv_fail", "acc1", "tok_fail").await;
    drv_fail.watch_channel_id = "ch_old_fail".to_string();
    drv_fail.watch_resource_id = "res_old_fail".to_string();
    drv_fail.watch_expiration = Some(now_ms + 1_800 * 1000);
    h.db.upsert_drive(&drv_fail).await.unwrap();

    // Return hard 400 so register_watch_channel fails immediately without retry delay.
    h.mock.push_watch(MockResponse::err(
        StatusCode::BAD_REQUEST,
        json!({ "error": { "code": 400, "message": "Invalid webhook address" } }),
    ));

    let renewed_fail = renew_expiring_watch_channels(&h.coord).await;
    assert_eq!(renewed_fail, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/channels/stop"),
        0,
        "failed watch renewal must NOT stop the existing channel"
    );
    let preserved_fail = h.db.get_drive("drv_fail").await.unwrap().unwrap();
    assert_eq!(preserved_fail.watch_channel_id, "ch_old_fail");
    assert_eq!(preserved_fail.watch_resource_id, "res_old_fail");
}

fn parse_prom_metric_value(snapshot: &str, metric: &str) -> Option<f64> {
    for line in snapshot.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix(metric) {
            if rest.starts_with(' ') || rest.starts_with('\t') {
                return rest.trim().parse::<f64>().ok();
            }
        }
    }
    None
}

#[tokio::test]
async fn test_local_only_meta_upload_staging_full_tree_and_full_local() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;

    let mut acc = h.seed_account("acc_up").await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();

    let drv = h.seed_drive("drv_up", "acc_up", "tok_up").await;
    let nodes = [
        make_folder_node("fld_movies", "drv_up", "drv_up", "Movies"),
        make_folder_node("fld_show_a", "drv_up", "fld_movies", "ShowA"),
        make_folder_node("fld_show_b", "drv_up", "fld_movies", "Action/Adventure"),
        make_folder_node("fld_dup_1", "drv_up", "fld_movies", "DupDir"),
        make_folder_node("fld_dup_2", "drv_up", "fld_movies", "DupDir"),
        make_file_node(
            "vid_a",
            "drv_up",
            "fld_show_a",
            "ep1.mkv",
            "video/x-matroska",
            100 * 1024 * 1024,
            "md5_a",
        ),
    ];
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();

    let mount_tmp = tempfile::TempDir::new().unwrap();
    let mount_dir = mount_tmp.path().join("mount_up");
    std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();
    std::fs::write(
        mount_dir.join("ShowA").join("ep1.mkv"),
        vec![0u8; 2 * 1024 * 1024],
    )
    .unwrap();

    // Seed local-only metadata files:
    // - root-level .nfo (resolves to mapping root fld_movies)
    // - sibling .nfo and .srt in ShowA (resolves to fld_show_a)
    // - sanitized slash directory Action／Adventure (resolves to fld_show_b)
    // - duplicate sibling directory DupDir (must keep first ID fld_dup_1)
    // - missing cloud folder GhostDir (must be skipped without failing sync)
    std::fs::create_dir_all(h.strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(h.strm_dir.join("Action\u{FF0F}Adventure")).unwrap();
    std::fs::create_dir_all(h.strm_dir.join("DupDir")).unwrap();
    std::fs::create_dir_all(h.strm_dir.join("GhostDir")).unwrap();
    std::fs::write(h.strm_dir.join("root.nfo"), "<root/>").unwrap();
    std::fs::write(h.strm_dir.join("ShowA").join("ep1.nfo"), "<ep1/>").unwrap();
    std::fs::write(
        h.strm_dir.join("ShowA").join("ep1.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nhi\n",
    )
    .unwrap();
    std::fs::write(
        h.strm_dir.join("Action\u{FF0F}Adventure").join("movie.nfo"),
        "<slash/>",
    )
    .unwrap();
    std::fs::write(h.strm_dir.join("DupDir").join("dup.nfo"), "<dup/>").unwrap();
    std::fs::write(h.strm_dir.join("GhostDir").join("ghost.nfo"), "<ghost/>").unwrap();

    let mut task = h.seed_task("task_up", "drv_up", "/MediaDrive/Movies").await;
    task.local_mount_root = mount_dir.to_string_lossy().to_string();
    task.min_video_size_mb = 1;
    task.meta_exts = ".nfo,.srt".to_string();
    task.upload_meta_whitelist = ".nfo,.srt".to_string();
    task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
    task.circuit_breaker_enabled = false;
    h.db.upsert_task(&task).await.unwrap();

    let dry_tree = h
        .coord
        .run_task_full_sync("task_up", SyncTriggerMode::FullTree, false, true)
        .await
        .expect("FullTree dry_run should succeed");
    assert_eq!(dry_tree.meta_uploaded, 5);
    assert!(dry_tree.errors.is_empty());
    let tree_upload_samples: Vec<String> = dry_tree
        .sample_actions
        .iter()
        .filter(|s| s.starts_with("[拟上传] "))
        .cloned()
        .collect();
    assert_eq!(tree_upload_samples.len(), 5);
    assert!(
        !tree_upload_samples.iter().any(|s| s.contains("GhostDir")),
        "missing cloud folder must be skipped"
    );

    let dry_local = h
        .coord
        .run_task_full_sync("task_up", SyncTriggerMode::FullLocal, false, true)
        .await
        .expect("FullLocal dry_run should succeed");
    assert_eq!(dry_local.meta_uploaded, 5);
    assert!(dry_local.errors.is_empty());
    let local_upload_samples: Vec<String> = dry_local
        .sample_actions
        .iter()
        .filter(|s| s.starts_with("[拟上传] "))
        .cloned()
        .collect();
    assert_eq!(
        local_upload_samples, tree_upload_samples,
        "FullLocal and FullTree dry_run upload sample ordering must match"
    );

    // Real FullTree upload must send all 5 resolved items with expected parent IDs.
    let real_tree = h
        .coord
        .run_task_full_sync("task_up", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("FullTree real upload should succeed");
    assert_eq!(real_tree.meta_uploaded, 5);
    assert!(real_tree.errors.is_empty());
    let reqs: Vec<String> = h
        .mock
        .upload_requests()
        .into_iter()
        .filter_map(|r| r.raw_body)
        .collect();
    assert_eq!(reqs.len(), 5);
    assert!(reqs.iter().any(|r| r.contains("\"fld_movies\"")));
    assert!(reqs.iter().filter(|r| r.contains("\"fld_show_a\"")).count() == 2);
    assert!(reqs.iter().any(|r| r.contains("\"fld_show_b\"")));
    assert!(
        reqs.iter().any(|r| r.contains("\"fld_dup_1\"")),
        "duplicate sibling directory must keep first ID"
    );
    assert!(
        !reqs.iter().any(|r| r.contains("\"fld_dup_2\"")),
        "duplicate sibling directory must not pick second ID"
    );
}

#[tokio::test]
async fn test_local_only_meta_staging_eliminates_per_file_sqlite_round_trips() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.write().await;
    let handle = strmflow::metrics::install_prometheus_recorder().unwrap();
    let h = TestHarness::new().await;
    h.seed_account("acc_perf").await;
    let drv = h.seed_drive("drv_perf", "acc_perf", "tok_perf").await;

    let mount_tmp = tempfile::TempDir::new().unwrap();
    let mount_dir = mount_tmp.path().join("mount_perf");
    let mut nodes = vec![make_folder_node(
        "fld_root", "drv_perf", "drv_perf", "Library",
    )];
    let show_count = 8usize;
    let season_count = 5usize;
    let files_per_dir = 8usize; // 8 * 5 * 8 = 320 local-only metadata files across 40 nested dirs
    let expected_uploads = show_count * season_count * files_per_dir;

    for s in 0..show_count {
        let show_id = format!("fld_show_{}", s);
        let show_name = format!("Show_{:02}", s);
        nodes.push(make_folder_node(
            &show_id, "drv_perf", "fld_root", &show_name,
        ));
        for k in 0..season_count {
            let season_id = format!("fld_s_{}_{}", s, k);
            let season_name = format!("Season_{:02}", k);
            nodes.push(make_folder_node(
                &season_id,
                "drv_perf",
                &show_id,
                &season_name,
            ));
            nodes.push(make_file_node(
                &format!("vid_{}_{}", s, k),
                "drv_perf",
                &season_id,
                "episode.mkv",
                "video/x-matroska",
                100 * 1024 * 1024,
                "md5_ep",
            ));

            let rel_dir = std::path::PathBuf::from(&show_name).join(&season_name);
            let strm_sub = h.strm_dir.join(&rel_dir);
            let mount_sub = mount_dir.join(&rel_dir);
            std::fs::create_dir_all(&strm_sub).unwrap();
            std::fs::create_dir_all(&mount_sub).unwrap();
            std::fs::write(mount_sub.join("episode.mkv"), vec![0u8; 2 * 1024 * 1024]).unwrap();

            for f in 0..files_per_dir {
                let ext = if f % 2 == 0 { "nfo" } else { "srt" };
                std::fs::write(strm_sub.join(format!("meta_{:02}.{}", f, ext)), "data").unwrap();
            }
        }
    }
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();

    let mut task = h
        .seed_task("task_perf", "drv_perf", "/MediaDrive/Library")
        .await;
    task.local_mount_root = mount_dir.to_string_lossy().to_string();
    task.min_video_size_mb = 1;
    task.meta_exts = ".nfo,.srt".to_string();
    task.upload_meta_whitelist = ".nfo,.srt".to_string();
    task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
    task.circuit_breaker_enabled = false;
    h.db.upsert_task(&task).await.unwrap();

    // Measure FullTree dry-run staging.
    let before_tree = parse_prom_metric_value(
        &handle.render(),
        "strmflow_sqlite_reader_wait_seconds_count",
    )
    .unwrap_or(0.0);
    let t_tree = std::time::Instant::now();
    let tree_stats = h
        .coord
        .run_task_full_sync("task_perf", SyncTriggerMode::FullTree, false, true)
        .await
        .expect("FullTree staging run should succeed");
    let tree_elapsed = t_tree.elapsed();
    let after_tree = parse_prom_metric_value(
        &handle.render(),
        "strmflow_sqlite_reader_wait_seconds_count",
    )
    .unwrap_or(0.0);
    let tree_reader_waits = (after_tree - before_tree) as u64;
    assert_eq!(tree_stats.meta_uploaded, expected_uploads);

    // Measure FullLocal dry-run staging.
    let before_local = parse_prom_metric_value(
        &handle.render(),
        "strmflow_sqlite_reader_wait_seconds_count",
    )
    .unwrap_or(0.0);
    let t_local = std::time::Instant::now();
    let local_stats = h
        .coord
        .run_task_full_sync("task_perf", SyncTriggerMode::FullLocal, false, true)
        .await
        .expect("FullLocal staging run should succeed");
    let local_elapsed = t_local.elapsed();
    let after_local = parse_prom_metric_value(
        &handle.render(),
        "strmflow_sqlite_reader_wait_seconds_count",
    )
    .unwrap_or(0.0);
    let local_reader_waits = (after_local - before_local) as u64;
    assert_eq!(local_stats.meta_uploaded, expected_uploads);

    eprintln!(
        "STAGING_BENCH files={} dirs={} FullTree(waits={}, elapsed={:?}) FullLocal(waits={}, elapsed={:?})",
        expected_uploads,
        show_count * season_count,
        tree_reader_waits,
        tree_elapsed,
        local_reader_waits,
        local_elapsed
    );

    // FullTree uses preloaded folder_id_cache (0 extra staging DB calls: only get_task + snapshot).
    // FullLocal batches all unique parent paths into 1 run_blocking call (get_task + snapshot + 1).
    // Use generous upper bounds well below the unoptimized per-file N (320) to stay flake-free
    // even when other integration tests run in parallel in the same binary.
    assert!(
        tree_reader_waits < 40,
        "FullTree staging must not perform per-file or per-dir SQLite lookups (got {} waits for {} files)",
        tree_reader_waits,
        expected_uploads
    );
    assert!(
        local_reader_waits < 40,
        "FullLocal staging must batch folder lookups into one run_blocking call (got {} waits for {} files)",
        local_reader_waits,
        expected_uploads
    );
}

#[tokio::test]
async fn test_full_tree_upload_overwrite_to_cloud_policies_and_errors() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    let mut acc = h.seed_account("acc_ovw").await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();

    let drv = h.seed_drive("drv_ovw", "acc_ovw", "tok_ovw_1").await;
    h.mock.set_upload_parent("nfo_1", "fld_show_a");
    let seed_tree = || {
        vec![
            make_folder_node("fld_movies", "drv_ovw", "drv_ovw", "Movies"),
            make_folder_node("fld_show_a", "drv_ovw", "fld_movies", "ShowA"),
            make_file_node(
                "vid_1",
                "drv_ovw",
                "fld_show_a",
                "ep1.mkv",
                "video/x-matroska",
                10 * 1024 * 1024,
                "md5_vid_1",
            ),
            make_file_node(
                "nfo_1",
                "drv_ovw",
                "fld_show_a",
                "ep1.nfo",
                "application/octet-stream",
                16,
                "md5_cloud_old",
            ),
        ]
    };
    h.db.replace_drive_tree(&drv, &seed_tree()).await.unwrap();

    let local_nfo = h.strm_dir.join("ShowA").join("ep1.nfo");
    std::fs::create_dir_all(local_nfo.parent().unwrap()).unwrap();
    std::fs::write(&local_nfo, "<local-overwrite-v1/>").unwrap();

    let mut task = h
        .seed_task("task_ovw", "drv_ovw", "/MediaDrive/Movies")
        .await;
    task.meta_exts = ".nfo".to_string();
    task.upload_meta_whitelist = ".nfo".to_string();
    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    task.circuit_breaker_enabled = false;
    h.db.upsert_task(&task).await.unwrap();

    let stats_local_upload = h
        .coord
        .run_task_full_sync("task_ovw", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("FullTree LocalUpload overwrite should succeed");
    assert_eq!(stats_local_upload.meta_uploaded, 1);
    assert!(stats_local_upload.errors.is_empty());
    let uploads_v1 = h.mock.upload_requests();
    assert_eq!(uploads_v1.len(), 1);
    assert_eq!(uploads_v1[0].method, "PATCH");
    assert_eq!(uploads_v1[0].path, "/upload/drive/v3/files/nfo_1");
    assert!(uploads_v1[0]
        .raw_body
        .as_deref()
        .unwrap_or("")
        .contains("<local-overwrite-v1/>"));

    h.mock.clear_requests();
    h.db.replace_drive_tree(&drv, &seed_tree()).await.unwrap();
    std::fs::write(&local_nfo, "<local-newer-wins-v2/>").unwrap();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    h.db.upsert_task(&task).await.unwrap();

    let stats_newer = h
        .coord
        .run_task_full_sync("task_ovw", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("FullTree NewerWins overwrite should succeed");
    assert_eq!(stats_newer.meta_uploaded, 1);
    assert!(stats_newer.errors.is_empty());
    let uploads_v2 = h.mock.upload_requests();
    assert_eq!(uploads_v2.len(), 1);
    assert_eq!(uploads_v2[0].method, "PATCH");
    assert_eq!(uploads_v2[0].path, "/upload/drive/v3/files/nfo_1");
    assert!(uploads_v2[0]
        .raw_body
        .as_deref()
        .unwrap_or("")
        .contains("<local-newer-wins-v2/>"));

    h.mock.clear_requests();
    h.db.replace_drive_tree(&drv, &seed_tree()).await.unwrap();
    h.mock.set_upload_fault(
        "nfo_1",
        MockResponse::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "upload rejected" } }),
        ),
    );
    let stats_http_err = h
        .coord
        .run_task_full_sync("task_ovw", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("FullTree upload HTTP error should be recorded in stats");
    assert_eq!(stats_http_err.meta_uploaded, 0);
    assert!(
        !stats_http_err.errors.is_empty(),
        "HTTP upload failure must populate stats.errors"
    );

    h.mock.clear_upload_fault("nfo_1");
    h.mock.clear_requests();
    acc.read_only_lock = true;
    h.db.upsert_account(&acc).await.unwrap();
    let stats_empty_pool = h
        .coord
        .run_task_full_sync("task_ovw", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("FullTree empty write-pool error should be recorded in stats");
    assert_eq!(stats_empty_pool.meta_uploaded, 0);
    assert!(
        !stats_empty_pool.errors.is_empty(),
        "empty write pool must populate stats.errors"
    );
    assert!(
        h.mock.upload_requests().is_empty(),
        "empty write pool must send zero upload requests"
    );
}

#[tokio::test]
async fn test_incremental_upload_overwrite_to_cloud_and_http_failure() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    let mut acc = h.seed_account("acc_inc_ovw").await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();

    let drv = h
        .seed_drive("drv_inc_ovw", "acc_inc_ovw", "tok_inc_ovw_1")
        .await;
    h.mock.set_upload_parent("nfo_inc", "fld_show_a");
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_inc_ovw", "drv_inc_ovw", "Movies"),
            make_folder_node("fld_show_a", "drv_inc_ovw", "fld_movies", "ShowA"),
            make_file_node(
                "vid_inc",
                "drv_inc_ovw",
                "fld_show_a",
                "ep1.mkv",
                "video/x-matroska",
                10 * 1024 * 1024,
                "md5_vid_inc",
            ),
            make_file_node(
                "nfo_inc",
                "drv_inc_ovw",
                "fld_show_a",
                "ep1.nfo",
                "application/octet-stream",
                16,
                "md5_cloud_init",
            ),
        ],
    )
    .await
    .unwrap();

    let local_nfo = h.strm_dir.join("ShowA").join("ep1.nfo");
    std::fs::create_dir_all(local_nfo.parent().unwrap()).unwrap();
    std::fs::write(&local_nfo, "<inc-local-upload-v1/>").unwrap();

    let mut task = h
        .seed_task("task_inc_ovw", "drv_inc_ovw", "/MediaDrive/Movies")
        .await;
    task.meta_exts = ".nfo".to_string();
    task.upload_meta_whitelist = ".nfo".to_string();
    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    h.db.upsert_task(&task).await.unwrap();

    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [{
            "fileId": "nfo_inc",
            "removed": false,
            "file": {
                "id": "nfo_inc",
                "driveId": "drv_inc_ovw",
                "name": "ep1.nfo",
                "parents": ["fld_show_a"],
                "mimeType": "application/octet-stream",
                "size": "18",
                "md5Checksum": "md5_cloud_change_1",
                "modifiedTime": "2023-11-14T22:13:20Z",
                "trashed": false
            }
        }],
        "newStartPageToken": "tok_inc_ovw_2"
    })));

    let res_v1 = h
        .coord
        .run_drive_incremental_sync("drv_inc_ovw", "TestIncLocalUpload", false)
        .await
        .expect("incremental LocalUpload should succeed");
    assert_eq!(res_v1.len(), 1);
    assert_eq!(res_v1[0].meta_uploaded, 1);
    assert!(res_v1[0].errors.is_empty());
    let up_v1 = h.mock.upload_requests();
    assert_eq!(up_v1.len(), 1);
    assert_eq!(up_v1[0].method, "PATCH");
    assert_eq!(up_v1[0].path, "/upload/drive/v3/files/nfo_inc");

    h.mock.clear_requests();
    std::fs::write(&local_nfo, "<inc-newer-wins-v2/>").unwrap();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    h.db.upsert_task(&task).await.unwrap();
    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [{
            "fileId": "nfo_inc",
            "removed": false,
            "file": {
                "id": "nfo_inc",
                "driveId": "drv_inc_ovw",
                "name": "ep1.nfo",
                "parents": ["fld_show_a"],
                "mimeType": "application/octet-stream",
                "size": "18",
                "md5Checksum": "md5_cloud_change_2",
                "modifiedTime": "2023-11-14T22:13:20Z",
                "trashed": false
            }
        }],
        "newStartPageToken": "tok_inc_ovw_3"
    })));

    let res_v2 = h
        .coord
        .run_drive_incremental_sync("drv_inc_ovw", "TestIncNewerWins", false)
        .await
        .expect("incremental NewerWins should succeed");
    assert_eq!(res_v2[0].meta_uploaded, 1);
    assert!(res_v2[0].errors.is_empty());
    let up_v2 = h.mock.upload_requests();
    assert_eq!(up_v2.len(), 1);
    assert!(up_v2[0]
        .raw_body
        .as_deref()
        .unwrap_or("")
        .contains("<inc-newer-wins-v2/>"));

    h.mock.clear_requests();
    h.mock.set_upload_fault(
        "nfo_inc",
        MockResponse::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "inc upload forbidden" } }),
        ),
    );
    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [{
            "fileId": "nfo_inc",
            "removed": false,
            "file": {
                "id": "nfo_inc",
                "driveId": "drv_inc_ovw",
                "name": "ep1.nfo",
                "parents": ["fld_show_a"],
                "mimeType": "application/octet-stream",
                "size": "18",
                "md5Checksum": "md5_cloud_change_3",
                "modifiedTime": "2023-11-14T22:13:20Z",
                "trashed": false
            }
        }],
        "newStartPageToken": "tok_inc_ovw_4"
    })));

    let res_err = h
        .coord
        .run_drive_incremental_sync("drv_inc_ovw", "TestIncUploadErr", false)
        .await
        .expect("incremental upload HTTP failure should record error");
    assert_eq!(res_err[0].meta_uploaded, 0);
    assert!(!res_err[0].errors.is_empty());
}

#[tokio::test]
async fn test_full_tree_upload_batch_cancellation_skips_orphan_strm_deletion() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    let mut acc = h.seed_account("acc_can_up").await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();

    let drv = h
        .seed_drive("drv_can_up", "acc_can_up", "tok_can_up_1")
        .await;
    h.mock.set_upload_parent("nfo_c1", "fld_show_a");
    h.mock.set_upload_parent("nfo_c2", "fld_show_a");
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_can_up", "drv_can_up", "Movies"),
            make_folder_node("fld_show_a", "drv_can_up", "fld_movies", "ShowA"),
            make_file_node(
                "vid_c1",
                "drv_can_up",
                "fld_show_a",
                "ep1.mkv",
                "video/x-matroska",
                10 * 1024 * 1024,
                "md5_vc1",
            ),
            make_file_node(
                "nfo_c1",
                "drv_can_up",
                "fld_show_a",
                "ep1.nfo",
                "application/octet-stream",
                16,
                "md5_old_c1",
            ),
            make_file_node(
                "nfo_c2",
                "drv_can_up",
                "fld_show_a",
                "ep2.nfo",
                "application/octet-stream",
                16,
                "md5_old_c2",
            ),
        ],
    )
    .await
    .unwrap();

    let show_dir = h.strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(show_dir.join("ep1.nfo"), "<local-c1/>").unwrap();
    std::fs::write(show_dir.join("ep2.nfo"), "<local-c2/>").unwrap();
    let orphan_strm = show_dir.join("orphan.strm");
    std::fs::write(&orphan_strm, "http://127.0.0.1:5244/d/old.mkv").unwrap();

    let mut task = h
        .seed_task("task_can_up", "drv_can_up", "/MediaDrive/Movies")
        .await;
    task.meta_exts = ".nfo".to_string();
    task.upload_meta_whitelist = ".nfo".to_string();
    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    task.meta_upload_streams = 1;
    task.meta_upload_cap = 1;
    task.circuit_breaker_enabled = false;
    h.db.upsert_task(&task).await.unwrap();

    // Fail the first gated upload so uploaded_nodes stays empty and cancellation propagates
    // through upload_pending_metadata_batch directly into scan_orphan_files.
    h.mock.set_upload_fault(
        "nfo_c1",
        MockResponse::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "gated fault" } }),
        ),
    );
    h.mock.set_upload_fault(
        "nfo_c2",
        MockResponse::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "gated fault" } }),
        ),
    );
    let (arrived, proceed) = h.mock.set_upload_gate(1);
    let ctrl = Arc::new(JobControl::new());
    let coord = h.coord.clone();
    let ctrl_run = ctrl.clone();
    let handle = tokio::spawn(async move {
        coord
            .run_task_full_sync_with_policy_and_control(
                "task_can_up",
                SyncTriggerMode::FullTree,
                false,
                false,
                DuplicateStrmPolicy::Skip,
                Some(ctrl_run.as_ref()),
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("first metadata upload should reach upload gate");
    ctrl.cancel();
    proceed.notify_one();

    let stats = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("cancelled full sync should finish promptly")
        .unwrap()
        .expect("cancelled full sync should return stats after skipping orphan scan");

    assert_eq!(stats.meta_uploaded, 0);
    assert_eq!(stats.strm_deleted, 0);
    assert_eq!(h.mock.upload_requests().len(), 1);
    assert!(
        orphan_strm.exists(),
        "mid-batch upload cancellation must skip scan_orphan_files so existing STRM files survive"
    );
}

#[tokio::test]
async fn test_incremental_self_upload_echo_suppression_end_to_end() {
    let _metrics_gate = SQLITE_METRICS_TEST_GATE.read().await;
    let h = TestHarness::new().await;
    let mut acc = h.seed_account("acc_echo").await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();

    let drv = h.seed_drive("drv_echo", "acc_echo", "tok_echo_1").await;
    h.mock.set_upload_parent("nfo_echo", "fld_show_a");
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_echo", "drv_echo", "Movies"),
            make_folder_node("fld_show_a", "drv_echo", "fld_movies", "ShowA"),
            make_file_node(
                "vid_echo",
                "drv_echo",
                "fld_show_a",
                "ep1.mkv",
                "video/x-matroska",
                10 * 1024 * 1024,
                "md5_vid_echo",
            ),
            make_file_node(
                "nfo_echo",
                "drv_echo",
                "fld_show_a",
                "ep1.nfo",
                "application/octet-stream",
                16,
                "md5_old_echo",
            ),
            make_file_node(
                "nfo_ext",
                "drv_echo",
                "fld_show_a",
                "ep2.nfo",
                "application/octet-stream",
                16,
                "md5_old_ext",
            ),
        ],
    )
    .await
    .unwrap();

    let show_dir = h.strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    let echo_nfo_path = show_dir.join("ep1.nfo");
    let ext_nfo_path = show_dir.join("ep2.nfo");
    std::fs::write(&echo_nfo_path, "<self-uploaded-nfo-body/>").unwrap();
    std::fs::write(&ext_nfo_path, "<local-old-ep2/>").unwrap();
    let uploaded_md5 = compute_file_md5(&echo_nfo_path).unwrap();

    let mut task = h
        .seed_task("task_echo", "drv_echo", "/MediaDrive/Movies")
        .await;
    task.meta_exts = ".nfo".to_string();
    task.upload_meta_whitelist = ".nfo".to_string();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.download_missing_meta = true;
    h.db.upsert_task(&task).await.unwrap();

    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [{
            "fileId": "nfo_echo",
            "removed": false,
            "file": {
                "id": "nfo_echo",
                "driveId": "drv_echo",
                "name": "ep1.nfo",
                "parents": ["fld_show_a"],
                "mimeType": "application/octet-stream",
                "size": "16",
                "md5Checksum": "md5_trigger_upload",
                "modifiedTime": "2023-11-14T22:13:20Z",
                "trashed": false
            }
        }],
        "newStartPageToken": "tok_echo_2"
    })));

    let first_run = h
        .coord
        .run_drive_incremental_sync("drv_echo", "TriggerSelfUpload", false)
        .await
        .expect("first incremental sync should upload nfo_echo");
    assert_eq!(first_run[0].meta_uploaded, 1);

    // Confirm CAS overlay folded uploaded_meta_nodes into SQLite gd_nodes.
    let db_nodes = h.db.list_all_drive_nodes("drv_echo").await.unwrap();
    let committed_echo = db_nodes
        .iter()
        .find(|n| n.id == "nfo_echo")
        .expect("nfo_echo must exist in SQLite after upload");
    assert_eq!(committed_echo.md5_checksum, uploaded_md5);
    assert_eq!(committed_echo.parent_id, "fld_show_a");

    // Switch to CloudOverwrite and alter local ep1.nfo so an unsuppressed echo would overwrite it.
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;
    h.db.upsert_task(&task).await.unwrap();
    std::fs::write(&echo_nfo_path, "<sentinel-preserved-when-echo-suppressed/>").unwrap();
    h.mock.clear_requests();
    h.mock.set_file_media(
        "nfo_ext",
        StatusCode::OK,
        b"<external-cloud-edit-body/>".to_vec(),
    );

    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [
            {
                "fileId": "nfo_echo",
                "removed": false,
                "file": {
                    "id": "nfo_echo",
                    "driveId": "drv_echo",
                    "name": "ep1.nfo",
                    "parents": ["fld_show_a"],
                    "mimeType": "application/octet-stream",
                    "size": "25",
                    "md5Checksum": uploaded_md5,
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": false
                }
            },
            {
                "fileId": "nfo_ext",
                "removed": false,
                "file": {
                    "id": "nfo_ext",
                    "driveId": "drv_echo",
                    "name": "ep2.nfo",
                    "parents": ["fld_show_a"],
                    "mimeType": "application/octet-stream",
                    "size": "27",
                    "md5Checksum": "md5_external_changed",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": false
                }
            }
        ],
        "newStartPageToken": "tok_echo_3"
    })));

    let second_run = h
        .coord
        .run_drive_incremental_sync("drv_echo", "ReplayEchoAndExternalEdit", false)
        .await
        .expect("second incremental sync should suppress echo and apply external edit");
    assert_eq!(second_run.len(), 1);
    assert_eq!(second_run[0].meta_downloaded, 1);
    assert_eq!(second_run[0].meta_uploaded, 0);
    assert!(second_run[0].errors.is_empty());

    assert!(
        h.mock.upload_requests().is_empty(),
        "replayed echo must not trigger any redundant upload"
    );
    assert_eq!(
        h.mock.count_requests("/drive/v3/files/nfo_echo"),
        0,
        "matching (id, md5_checksum) echo must trigger zero downloads"
    );
    assert_eq!(
        h.mock.count_requests("/drive/v3/files/nfo_ext"),
        1,
        "external changed-MD5 edit must download updated metadata"
    );
    assert_eq!(
        std::fs::read_to_string(&echo_nfo_path).unwrap(),
        "<sentinel-preserved-when-echo-suppressed/>"
    );
    assert_eq!(
        std::fs::read_to_string(&ext_nfo_path).unwrap(),
        "<external-cloud-edit-body/>"
    );
}
