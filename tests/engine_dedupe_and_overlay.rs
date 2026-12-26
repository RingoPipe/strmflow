mod common;

use axum::http::StatusCode;
use chrono::Utc;
use common::{drive_folder_json, drive_video_json, MockDriveServer, MockResponse, TestHarness};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::{JobControl, SyncCoordinator};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::models::{
    AccountDriveRole, AccountPool, CloudNode, DriveDedupeOptions, DriveRecord, GoogleAccount,
    GoogleAuthType, PathRule, PoolScheduleStrategy, RcloneTarget, SizeMismatchPolicy,
};

// ---------------------------------------------------------------------------
// Local helpers for CloudNode construction and live-dedupe mock Google Drive
// ---------------------------------------------------------------------------

fn make_folder(drive_id: &str, id: &str, parent_id: &str, name: &str, mtime: i64) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: "application/vnd.google-apps.folder".to_string(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: mtime,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_file(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    mime_type: &str,
    size: i64,
    md5: &str,
    mtime: i64,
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
        modified_time: mtime,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

struct DedupeHarness {
    coord: SyncCoordinator,
    gdrive: GoogleDriveHub,
    db: Database,
    mock: MockDriveServer,
    _inner: TestHarness,
}

impl DedupeHarness {
    async fn new() -> Self {
        let inner = TestHarness::new().await;
        inner
            .mock
            .set_default_start_page_token("tok_dedupe_catchup");
        let coord = inner.coord.clone();
        let gdrive = inner.gdrive.clone();
        let db = inner.db.clone();
        let mock = inner.mock.clone();

        Self {
            coord,
            gdrive,
            db,
            mock,
            _inner: inner,
        }
    }

    async fn seed_rw_drive(&self, drive_id: &str, account_id: &str) -> DriveRecord {
        self.seed_account(account_id, false, true).await;
        let drv = self.seed_drive(drive_id, account_id, "").await;
        self.db
            .upsert_account_drive_role(&AccountDriveRole {
                account_id: account_id.to_string(),
                drive_id: drive_id.to_string(),
                role: "content_manager".to_string(),
                can_read: true,
                can_upload: true,
                can_trash_move: true,
                error: String::new(),
                checked_at: Utc::now(),
            })
            .await
            .unwrap();
        drv
    }

    async fn seed_account(&self, id: &str, read_only_lock: bool, enabled: bool) -> GoogleAccount {
        let acc = GoogleAccount {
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
            qps_limit: Some(100.0),
            enabled,
            read_only_lock,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        self.db.upsert_account(&acc).await.expect("upsert account");
        self.gdrive
            .auth()
            .seed_access_token(id, &format!("mock_tok_{}", id));
        acc
    }

    async fn seed_drive(&self, drive_id: &str, account_id: &str, pool_id: &str) -> DriveRecord {
        let drv = DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: account_id.to_string(),
            watch_account_id: String::new(),
            pool_id: pool_id.to_string(),
            pull_concurrency_mode: "manual".to_string(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        self.db.upsert_drive(&drv).await.expect("upsert drive");
        drv
    }
}

// ===========================================================================
// 1. StagedTreeOverlay tests (multi-step inserts, renames, folder reparenting,
//    soft-deletes, path resolution, orphan backfill, and rollback/commit)
// ===========================================================================

#[tokio::test]
async fn test_overlay_multi_step_insert_rename_reparent_soft_delete_and_commit() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_ov", "acc1", "tok_1").await;
    h.seed_task("task_ov", "drv_ov", "/MediaDrive/Movies").await;

    // Initial SQLite tree:
    // /MediaDrive/Movies/Action/Hero.mkv
    // /MediaDrive/Movies/OldDir/Legacy.mkv
    // /MediaDrive/Movies/Sibling.mkv (two duplicate IDs: vid_sib_1 and vid_sib_2)
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_ov", "fld_movies", "drv_ov", "Movies", 1_700_000_000),
            make_folder(
                "drv_ov",
                "fld_action",
                "fld_movies",
                "Action",
                1_700_000_000,
            ),
            make_file(
                "drv_ov",
                "vid_hero",
                "fld_action",
                "Hero.mkv",
                "video/x-matroska",
                4096,
                "md5_hero",
                1_700_000_000,
            ),
            make_folder("drv_ov", "fld_old", "fld_movies", "OldDir", 1_700_000_000),
            make_file(
                "drv_ov",
                "vid_legacy",
                "fld_old",
                "Legacy.mkv",
                "video/x-matroska",
                2048,
                "md5_legacy",
                1_700_000_000,
            ),
            make_file(
                "drv_ov",
                "vid_sib_1",
                "fld_movies",
                "Sibling.mkv",
                "video/x-matroska",
                1024,
                "md5_sib",
                1_700_000_000,
            ),
            make_file(
                "drv_ov",
                "vid_sib_2",
                "fld_movies",
                "Sibling.mkv",
                "video/x-matroska",
                1024,
                "md5_sib",
                1_700_000_010,
            ),
        ],
    )
    .await
    .expect("seed initial tree");
    h.db.refresh_drive_stats_and_token("drv_ov", "tok_1")
        .await
        .expect("set initial token");

    // Seed matching local .strm files on disk.
    let hero_old_strm = h.strm_dir.join("Action").join("Hero.strm");
    let legacy_strm = h.strm_dir.join("OldDir").join("Legacy.strm");
    let sibling_strm = h.strm_dir.join("Sibling.strm");
    std::fs::create_dir_all(hero_old_strm.parent().unwrap()).unwrap();
    std::fs::create_dir_all(legacy_strm.parent().unwrap()).unwrap();
    std::fs::write(
        &hero_old_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Action/Hero.mkv",
    )
    .unwrap();
    std::fs::write(
        &legacy_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/OldDir/Legacy.mkv",
    )
    .unwrap();
    std::fs::write(
        &sibling_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Sibling.mkv",
    )
    .unwrap();

    // Multi-step batch:
    // 1. Insert new folder SciFi + file Dune.mkv inside SciFi
    // 2. Rename & reparent Action -> SciFi/SciFiAction (moves Hero.mkv subtree)
    // 3. Soft-delete OldDir (trashed: true) -> removes Legacy.mkv subtree
    // 4. Soft-delete vid_sib_1 while vid_sib_2 survives -> Sibling.strm must be spared
    let batch_payload = json!({
        "newStartPageToken": "tok_2",
        "changes": [
            {
                "fileId": "fld_scifi",
                "removed": false,
                "file": drive_folder_json("fld_scifi", "fld_movies", "SciFi")
            },
            {
                "fileId": "vid_dune",
                "removed": false,
                "file": drive_video_json("vid_dune", "fld_scifi", "Dune.mkv", 8192)
            },
            {
                "fileId": "fld_action",
                "removed": false,
                "file": drive_folder_json("fld_action", "fld_scifi", "SciFiAction")
            },
            {
                "fileId": "fld_old",
                "removed": false,
                "file": {
                    "id": "fld_old",
                    "name": "OldDir",
                    "parents": ["fld_movies"],
                    "mimeType": "application/vnd.google-apps.folder",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": true
                }
            },
            {
                "fileId": "vid_sib_1",
                "removed": false,
                "file": {
                    "id": "vid_sib_1",
                    "name": "Sibling.mkv",
                    "parents": ["fld_movies"],
                    "mimeType": "video/x-matroska",
                    "size": "1024",
                    "md5Checksum": "md5_sib",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": true
                }
            }
        ]
    });

    // Phase A: Dry-run must simulate overlay resolution without touching SQLite or disk.
    h.mock.push_changes(MockResponse::ok(batch_payload.clone()));
    let dry_reports = h
        .coord
        .run_drive_incremental_sync("drv_ov", "TestDryRun", true)
        .await
        .expect("dry-run incremental sync should succeed");
    assert_eq!(dry_reports.len(), 1);
    assert!(dry_reports[0].dry_run);
    assert!(
        dry_reports[0].strm_created >= 2,
        "dry-run should plan Dune.strm and reparented Hero.strm, got {:?}",
        dry_reports[0]
    );
    assert_eq!(
        dry_reports[0].duplicate_siblings_spared, 1,
        "dry-run overlay should detect surviving duplicate sibling"
    );

    // SQLite & disk must be completely untouched after dry-run (rollback consistency).
    let drv_after_dry = h.db.get_drive("drv_ov").await.unwrap().unwrap();
    assert_eq!(drv_after_dry.start_page_token, "tok_1");
    assert!(
        h.db.get_node("vid_dune").await.unwrap().is_none(),
        "dry-run must not persist staged inserts"
    );
    assert!(
        h.db.get_node("fld_old").await.unwrap().is_some(),
        "dry-run must not delete soft-deleted folder"
    );
    let action_after_dry = h.db.get_node("fld_action").await.unwrap().unwrap();
    assert_eq!(action_after_dry.parent_id, "fld_movies");
    assert_eq!(action_after_dry.name, "Action");
    assert!(hero_old_strm.exists());
    assert!(legacy_strm.exists());
    assert!(sibling_strm.exists());
    assert!(!h.strm_dir.join("SciFi").join("Dune.strm").exists());

    // Phase B: Live commit must apply all overlay mutations atomically to SQLite and disk.
    h.mock.push_changes(MockResponse::ok(batch_payload));
    let live_reports = h
        .coord
        .run_drive_incremental_sync("drv_ov", "TestLiveCommit", false)
        .await
        .expect("live incremental sync should succeed");
    assert_eq!(live_reports.len(), 1);
    assert_eq!(live_reports[0].duplicate_siblings_spared, 1);

    // Verify SQLite committed state matches overlay exactly.
    let drv_after_live = h.db.get_drive("drv_ov").await.unwrap().unwrap();
    assert_eq!(drv_after_live.start_page_token, "tok_2");

    let scifi_node = h.db.get_node("fld_scifi").await.unwrap().unwrap();
    assert_eq!(scifi_node.parent_id, "fld_movies");
    let dune_node = h.db.get_node("vid_dune").await.unwrap().unwrap();
    assert_eq!(dune_node.parent_id, "fld_scifi");

    let action_node = h.db.get_node("fld_action").await.unwrap().unwrap();
    assert_eq!(action_node.parent_id, "fld_scifi");
    assert_eq!(action_node.name, "SciFiAction");

    assert!(
        h.db.get_node("fld_old").await.unwrap().is_none(),
        "soft-deleted folder must be removed from SQLite"
    );
    assert!(
        h.db.get_node("vid_legacy").await.unwrap().is_none(),
        "child of soft-deleted folder must be removed from SQLite"
    );
    assert!(
        h.db.get_node("vid_sib_1").await.unwrap().is_none(),
        "soft-deleted sibling must be removed from SQLite"
    );
    assert!(
        h.db.get_node("vid_sib_2").await.unwrap().is_some(),
        "surviving sibling must remain in SQLite"
    );

    // Verify disk STRM layout matches overlay path resolution.
    let dune_strm = h.strm_dir.join("SciFi").join("Dune.strm");
    let hero_new_strm = h
        .strm_dir
        .join("SciFi")
        .join("SciFiAction")
        .join("Hero.strm");
    assert!(dune_strm.exists(), "Dune.strm must be created");
    assert!(
        hero_new_strm.exists(),
        "reparented Hero.strm must exist at new path"
    );
    let hero_content = std::fs::read_to_string(&hero_new_strm).unwrap();
    assert!(
        hero_content.contains("MediaDrive/Movies/SciFi/SciFiAction/Hero.mkv"),
        "Hero.strm URL should reflect reparented+renamed path, got: {}",
        hero_content
    );
    assert!(
        !hero_old_strm.exists(),
        "old Action/Hero.strm must be removed after folder reparent+rename"
    );
    assert!(
        !legacy_strm.exists(),
        "OldDir/Legacy.strm must be removed after folder soft-delete"
    );
    assert!(
        sibling_strm.exists(),
        "Sibling.strm must be spared because vid_sib_2 still exists"
    );
}

#[tokio::test]
async fn test_overlay_orphan_ancestor_backfill_and_unresolved_token_deferral() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_bf", "acc1", "tok_bf_1").await;
    h.seed_task("task_bf", "drv_bf", "/MediaDrive/Shows").await;

    h.db.replace_drive_tree(
        &drv,
        &[make_folder(
            "drv_bf",
            "fld_shows",
            "drv_bf",
            "Shows",
            1_700_000_000,
        )],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_bf", "tok_bf_1")
        .await
        .unwrap();

    // Subcase A: vid_ep1 arrives under missing 2-level ancestor chain (fld_s1 -> fld_series -> fld_shows).
    // Overlay must backfill both missing ancestors via GET /drive/v3/files/:id and resolve the path.
    h.mock.set_file_by_id(
        "fld_s1",
        MockResponse::ok(drive_folder_json("fld_s1", "fld_series", "Season 1")),
    );
    h.mock.set_file_by_id(
        "fld_series",
        MockResponse::ok(drive_folder_json("fld_series", "fld_shows", "Andor")),
    );
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_bf_2",
        "changes": [
            {
                "fileId": "vid_ep1",
                "removed": false,
                "file": drive_video_json("vid_ep1", "fld_s1", "S01E01.mkv", 5000)
            }
        ]
    })));

    let res = h
        .coord
        .run_drive_incremental_sync("drv_bf", "TestBackfill", false)
        .await
        .expect("backfill incremental sync should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].strm_created, 1);

    let ep_strm = h
        .strm_dir
        .join("Andor")
        .join("Season 1")
        .join("S01E01.strm");
    assert!(
        ep_strm.exists(),
        "backfilled ancestor chain must resolve S01E01.strm"
    );
    assert!(h.db.get_node("fld_series").await.unwrap().is_some());
    assert!(h.db.get_node("fld_s1").await.unwrap().is_some());
    assert!(h.db.get_node("vid_ep1").await.unwrap().is_some());
    assert_eq!(
        h.db.get_drive("drv_bf")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_bf_2"
    );

    // Subcase B: vid_lost arrives under an ancestor that returns 404.
    // Overlay cannot resolve path -> start_page_token MUST NOT advance (defer_token_advance).
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_bf_3",
        "changes": [
            {
                "fileId": "vid_lost",
                "removed": false,
                "file": drive_video_json("vid_lost", "fld_missing_404", "Lost.mkv", 4096)
            }
        ]
    })));

    let _ = h
        .coord
        .run_drive_incremental_sync("drv_bf", "TestUnresolvedOrphan", false)
        .await
        .expect("unresolved orphan sync should complete without error");
    assert_eq!(
        h.db.get_drive("drv_bf")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_bf_2",
        "unresolved orphan must defer start_page_token advancement"
    );
}

#[tokio::test]
async fn test_overlay_cas_token_mismatch_rolls_back_stale_batch() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_cas", "acc1", "tok_cas_1").await;
    h.seed_task("task_cas", "drv_cas", "/MediaDrive/Movies")
        .await;

    h.db.replace_drive_tree(
        &drv,
        &[make_folder(
            "drv_cas",
            "fld_movies",
            "drv_cas",
            "Movies",
            1_700_000_000,
        )],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_cas", "tok_cas_1")
        .await
        .unwrap();

    // First /drive/v3/changes call is gated; while paused, advance the token externally.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_cas_stale",
        "changes": [
            {
                "fileId": "vid_stale",
                "removed": false,
                "file": drive_video_json("vid_stale", "fld_movies", "Stale.mkv", 2048)
            }
        ]
    })));
    // Second call (CAS retry from tok_cas_external) returns empty changes.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_cas_external",
        "changes": []
    })));
    let (arrived, proceed) = h.mock.set_changes_gate(1);

    let coord = h.coord.clone();
    let sync_handle = tokio::spawn(async move {
        coord
            .run_drive_incremental_sync("drv_cas", "TestCas", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("changes request 1 should arrive at gate");

    // Externally advance start_page_token (simulating a concurrent full-tree rebuild commit).
    h.db.refresh_drive_stats_and_token("drv_cas", "tok_cas_external")
        .await
        .expect("advance token externally");
    proceed.notify_one();

    let reports = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("sync should finish promptly")
        .expect("task should not panic")
        .expect("CAS retry should succeed cleanly");
    assert!(
        reports.is_empty(),
        "CAS retry observed empty changes from tok_cas_external"
    );

    assert!(
        h.db.get_node("vid_stale").await.unwrap().is_none(),
        "stale overlay batch must not be committed after CAS token mismatch"
    );
    assert_eq!(
        h.db.get_drive("drv_cas")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_cas_external"
    );
}

// ===========================================================================
// 2. Duplicate detection & dedupe policy / execution guardrails
// ===========================================================================

#[tokio::test]
async fn test_dedupe_dry_run_grouping_policies_and_empty_dirs() {
    let h = DedupeHarness::new().await;
    // Account is read-only locked: dry_run MUST still succeed with zero cloud HTTP calls!
    h.seed_account("acc_ro", true, true).await;
    let drv = h.seed_drive("drv_dd", "acc_ro", "").await;

    // Seed tree with:
    // - Duplicate dirs: Movies (fld_m1: 2 children, fld_m2: 1 child) -> merge fld_m2 into fld_m1
    // - Exact duplicate siblings: Same.mkv (vid_same_1, vid_same_2; same size & MD5)
    // - 0B file alongside normal file + standalone 0B file + Google Doc 0B (must be preserved)
    // - Mismatched video siblings: Movie.mkv (10MB old vs 5MB new)
    // - Mismatched metadata siblings: Movie.nfo (100B old vs 50B new)
    // - Nested empty dirs: EmptyOuter/EmptyInner (both should be cleaned bottom-up)
    // - Out-of-scope duplicate in /MediaDrive/Other
    let initial_nodes = [
        make_folder("drv_dd", "fld_m1", "drv_dd", "Movies", 1_700_000_000),
        make_folder("drv_dd", "fld_m2", "drv_dd", "Movies", 1_700_000_005),
        make_file(
            "drv_dd",
            "vid_m1_a",
            "fld_m1",
            "UniqueA.mkv",
            "video/x-matroska",
            3000,
            "md5_ua",
            1_700_000_000,
        ),
        make_file(
            "drv_dd",
            "vid_m1_b",
            "fld_m1",
            "UniqueB.mkv",
            "video/x-matroska",
            3000,
            "md5_ub",
            1_700_000_000,
        ),
        make_file(
            "drv_dd",
            "vid_m2_c",
            "fld_m2",
            "UniqueC.mkv",
            "video/x-matroska",
            3000,
            "md5_uc",
            1_700_000_000,
        ),
        // Exact duplicate sibling pair
        make_file(
            "drv_dd",
            "vid_same_1",
            "fld_m1",
            "Same.mkv",
            "video/x-matroska",
            4096,
            "md5_same",
            1_700_000_010,
        ),
        make_file(
            "drv_dd",
            "vid_same_2",
            "fld_m1",
            "Same.mkv",
            "video/x-matroska",
            4096,
            "md5_same",
            1_700_000_020,
        ),
        // 0B file alongside normal file + standalone 0B + Google Docs 0B
        make_file(
            "drv_dd",
            "vid_zero_dup",
            "fld_m1",
            "ZeroPair.mkv",
            "video/x-matroska",
            0,
            "",
            1_700_000_001,
        ),
        make_file(
            "drv_dd",
            "vid_norm_dup",
            "fld_m1",
            "ZeroPair.mkv",
            "video/x-matroska",
            8192,
            "md5_zp",
            1_700_000_002,
        ),
        make_file(
            "drv_dd",
            "vid_zero_solo",
            "fld_m1",
            "Empty.mkv",
            "video/x-matroska",
            0,
            "",
            1_700_000_003,
        ),
        make_file(
            "drv_dd",
            "gdoc_zero",
            "fld_m1",
            "Notes",
            "application/vnd.google-apps.document",
            0,
            "",
            1_700_000_004,
        ),
        // Size-mismatched video pair (big+old vs small+new)
        make_file(
            "drv_dd",
            "vid_big_old",
            "fld_m1",
            "Conflict.mkv",
            "video/x-matroska",
            10_000_000,
            "md5_big",
            1_700_000_100,
        ),
        make_file(
            "drv_dd",
            "vid_small_new",
            "fld_m1",
            "Conflict.mkv",
            "video/x-matroska",
            5_000_000,
            "md5_small",
            1_700_000_200,
        ),
        // Size-mismatched metadata pair (big+old vs small+new)
        make_file(
            "drv_dd",
            "nfo_big_old",
            "fld_m1",
            "Conflict.nfo",
            "application/xml",
            1000,
            "md5_nfo1",
            1_700_000_100,
        ),
        make_file(
            "drv_dd",
            "nfo_small_new",
            "fld_m1",
            "Conflict.nfo",
            "application/xml",
            500,
            "md5_nfo2",
            1_700_000_200,
        ),
        // Nested empty folders under Movies
        make_folder(
            "drv_dd",
            "fld_empty_outer",
            "fld_m1",
            "EmptyOuter",
            1_700_000_000,
        ),
        make_folder(
            "drv_dd",
            "fld_empty_inner",
            "fld_empty_outer",
            "EmptyInner",
            1_700_000_000,
        ),
        // Out-of-scope duplicate outside /MediaDrive/Movies
        make_folder("drv_dd", "fld_other", "drv_dd", "Other", 1_700_000_000),
        make_file(
            "drv_dd",
            "vid_other_1",
            "fld_other",
            "Outside.mkv",
            "video/x-matroska",
            1024,
            "md5_o",
            1_700_000_000,
        ),
        make_file(
            "drv_dd",
            "vid_other_2",
            "fld_other",
            "Outside.mkv",
            "video/x-matroska",
            1024,
            "md5_o",
            1_700_000_001,
        ),
    ];
    let initial_count = initial_nodes.len();
    h.db.replace_drive_tree(&drv, &initial_nodes)
        .await
        .expect("seed dedupe tree");

    // 1) SmartByType scoped to /MediaDrive/Movies:
    //    - merges Movies (1 dir merged, 1 child moved, 1 dup dir trashed)
    //    - trashes 1 identical file (vid_same_1; keeps newest vid_same_2)
    //    - trashes 2 zero-byte files (vid_zero_dup + vid_zero_solo; spares gdoc_zero)
    //    - Conflict.mkv (video) -> keeps largest (vid_big_old), trashes vid_small_new
    //    - Conflict.nfo (non-video) -> keeps newest (nfo_small_new), trashes nfo_big_old
    //    - trashes 2 nested empty dirs bottom-up (EmptyInner then EmptyOuter)
    //    - ignores /MediaDrive/Other/Outside.mkv because of path_prefix
    let opts_smart = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/MediaDrive/Movies".to_string(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        size_mismatch_policy: SizeMismatchPolicy::SmartByType,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };
    let rep_smart = h
        .coord
        .reconcile_drive_duplicates("drv_dd", &opts_smart)
        .await
        .expect("dry-run SmartByType should succeed even when read-only locked");
    assert!(rep_smart.dry_run);
    assert_eq!(rep_smart.dirs_merged, 1);
    assert_eq!(rep_smart.children_moved, 1);
    assert_eq!(rep_smart.duplicate_dirs_trashed, 1);
    assert_eq!(rep_smart.identical_files_trashed, 1);
    assert_eq!(rep_smart.zero_byte_files_trashed, 2);
    assert_eq!(rep_smart.mismatch_files_trashed, 2);
    assert_eq!(rep_smart.empty_dirs_trashed, 2);
    assert_eq!(rep_smart.remaining_duplicate_groups, 0);
    assert!(rep_smart.errors.is_empty());

    // Confirm SmartByType chose vid_small_new to trash for video and nfo_big_old for metadata.
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_smaller_file" && a.node_id == "vid_small_new"));
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_big_old"));
    assert!(
        !rep_smart.actions.iter().any(|a| a.node_id == "gdoc_zero"),
        "Google Docs 0B file must never be trashed"
    );
    assert!(
        !rep_smart
            .actions
            .iter()
            .any(|a| a.node_id == "vid_other_1" || a.node_id == "vid_other_2"),
        "out-of-scope duplicates must not be touched"
    );

    // 2) RenameKeepAll policy renames both mismatched files instead of trashing them.
    let opts_rename = DriveDedupeOptions {
        size_mismatch_policy: SizeMismatchPolicy::RenameKeepAll,
        ..opts_smart.clone()
    };
    let rep_rename = h
        .coord
        .reconcile_drive_duplicates("drv_dd", &opts_rename)
        .await
        .expect("dry-run RenameKeepAll should succeed");
    assert_eq!(rep_rename.mismatch_files_trashed, 0);
    assert_eq!(rep_rename.mismatch_files_renamed, 2);
    assert_eq!(rep_rename.remaining_duplicate_groups, 0);

    // 3) Skip policy leaves both mismatched groups untouched and counts them.
    let opts_skip = DriveDedupeOptions {
        size_mismatch_policy: SizeMismatchPolicy::Skip,
        ..opts_smart
    };
    let rep_skip = h
        .coord
        .reconcile_drive_duplicates("drv_dd", &opts_skip)
        .await
        .expect("dry-run Skip should succeed");
    assert_eq!(rep_skip.mismatch_files_trashed, 0);
    assert_eq!(rep_skip.mismatch_groups_skipped, 2);
    assert_eq!(rep_skip.remaining_duplicate_groups, 2);

    // Dry-run must have issued ZERO cloud HTTP requests and left SQLite completely intact.
    assert!(h.mock.patch_requests().is_empty());
    assert_eq!(h.mock.count_requests("/drive/v3/files"), 0);
    let db_nodes = h.db.list_all_drive_nodes("drv_dd").await.unwrap();
    // replace_drive_tree adds the drive root node + initial_nodes
    assert!(db_nodes.len() >= initial_count);
}

#[tokio::test]
async fn test_dedupe_write_access_and_read_only_lock_guardrails() {
    let h = DedupeHarness::new().await;
    let acc_locked = h.seed_account("acc_locked", true, true).await;
    let acc_viewer = h.seed_account("acc_viewer", false, true).await;
    let acc_contrib = h.seed_account("acc_contrib", false, true).await;
    let acc_cm = h.seed_account("acc_cm", false, true).await;
    let acc_disabled = h.seed_account("acc_disabled", false, false).await;

    let make_role =
        |aid: &str, role: &str, can_upload: bool, can_trash_move: bool| AccountDriveRole {
            account_id: aid.to_string(),
            drive_id: "drv_guard".to_string(),
            role: role.to_string(),
            can_read: true,
            can_upload,
            can_trash_move,
            error: String::new(),
            checked_at: Utc::now(),
        };

    let viewer_role = make_role("acc_viewer", "viewer", false, false);
    let contrib_role = make_role("acc_contrib", "contributor", true, false);
    let cm_role = make_role("acc_cm", "content_manager", true, true);
    let err_role = make_role("acc_cm", "error", false, false);

    // Direct unit-level assertions on `SyncCoordinator::is_account_writable_for_drive`.
    assert!(!SyncCoordinator::is_account_writable_for_drive(
        &acc_locked,
        Some(&cm_role),
        true
    ));
    assert!(!SyncCoordinator::is_account_writable_for_drive(
        &acc_disabled,
        Some(&cm_role),
        true
    ));
    assert!(!SyncCoordinator::is_account_writable_for_drive(
        &acc_viewer,
        Some(&viewer_role),
        true
    ));
    assert!(
        SyncCoordinator::is_account_writable_for_drive(&acc_contrib, Some(&contrib_role), false),
        "contributor can upload when trash/move is not required"
    );
    assert!(
        !SyncCoordinator::is_account_writable_for_drive(&acc_contrib, Some(&contrib_role), true),
        "contributor cannot perform trash/move dedupe operations"
    );
    assert!(SyncCoordinator::is_account_writable_for_drive(
        &acc_cm,
        Some(&cm_role),
        true
    ));
    assert!(
        SyncCoordinator::is_account_writable_for_drive(&acc_cm, Some(&err_role), true),
        "transient probe error must not permanently block an unlocked account"
    );

    // Persist roles and pools in SQLite.
    h.db.upsert_account_drive_role(&viewer_role).await.unwrap();
    h.db.upsert_account_drive_role(&contrib_role).await.unwrap();
    h.db.upsert_account_drive_role(&cm_role).await.unwrap();

    h.db.upsert_pool(&AccountPool {
        id: "pool_ro".to_string(),
        name: "ReadOnlyPool".to_string(),
        description: String::new(),
        account_ids: vec!["acc_locked".to_string(), "acc_viewer".to_string()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .await
    .unwrap();
    h.db.upsert_pool(&AccountPool {
        id: "pool_rw".to_string(),
        name: "WritablePool".to_string(),
        description: String::new(),
        account_ids: vec!["acc_viewer".to_string(), "acc_cm".to_string()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .await
    .unwrap();

    // Case 1: Drive with read-only locked primary account -> live dedupe MUST fail.
    let drv_ro = h.seed_drive("drv_guard", "acc_locked", "").await;
    h.db.replace_drive_tree(&drv_ro, &[]).await.unwrap();

    let live_opts = DriveDedupeOptions {
        dry_run: false,
        ..Default::default()
    };
    let err_ro = h
        .coord
        .reconcile_drive_duplicates("drv_guard", &live_opts)
        .await
        .expect_err("live dedupe must reject read-only locked account");
    assert!(
        err_ro.to_string().contains("只读保护锁") || err_ro.to_string().contains("写权限"),
        "unexpected error message: {}",
        err_ro
    );

    let spawn_err = h
        .coord
        .spawn_reconcile_drive_duplicates("drv_guard", live_opts)
        .await
        .expect_err("spawn_reconcile_drive_duplicates must reject read-only locked account");
    assert!(
        spawn_err.to_string().contains("只读保护锁") || spawn_err.to_string().contains("写权限")
    );

    // Case 2: Primary account is unlocked content_manager, but explicit `write_pool_id = "pool_ro"`
    // has no writable accounts -> MUST fail without silently falling back to primary account!
    let drv_cm = h.seed_drive("drv_guard", "acc_cm", "").await;
    let opts_bad_pool = DriveDedupeOptions {
        dry_run: false,
        write_pool_id: "pool_ro".to_string(),
        ..Default::default()
    };
    let err_pool = h
        .coord
        .reconcile_drive_duplicates("drv_guard", &opts_bad_pool)
        .await
        .expect_err("explicit read-only write_pool_id must not fall back to primary");
    assert!(
        err_pool.to_string().contains("所选写入号池"),
        "unexpected pool error: {}",
        err_pool
    );

    // Case 3: Explicit `write_pool_id = "pool_rw"` filters out acc_viewer and selects acc_cm.
    let (write_accts, pool_key, _, _) = h
        .coord
        .resolve_drive_write_pool(&drv_cm, &acc_cm, Some("pool_rw"), true)
        .await;
    assert_eq!(pool_key, "write:pool_rw");
    assert_eq!(write_accts.len(), 1);
    assert_eq!(write_accts[0].id, "acc_cm");

    // Zero cloud mutations occurred during rejected checks.
    assert!(h.mock.patch_requests().is_empty());
}

#[tokio::test]
async fn test_dedupe_live_execution_empty_vs_non_empty_folder_guardrail() {
    let h = DedupeHarness::new().await;
    h.seed_account("acc_rw", false, true).await;
    let drv = h.seed_drive("drv_live", "acc_rw", "").await;

    h.db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_rw".to_string(),
        drive_id: "drv_live".to_string(),
        role: "content_manager".to_string(),
        can_read: true,
        can_upload: true,
        can_trash_move: true,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .await
    .unwrap();

    // Mark `fld_has_unsynced` as having a live child in Google Drive even though SQLite thinks it's empty.
    h.mock.mark_cloud_folder_non_empty("fld_has_unsynced");

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_live", "fld_root_sub", "drv_live", "Lib", 1_700_000_000),
            // Duplicate folders: primary has 2 files, secondary has 1 file
            make_folder(
                "drv_live",
                "fld_dup_prim",
                "fld_root_sub",
                "DupDir",
                1_700_000_000,
            ),
            make_folder(
                "drv_live",
                "fld_dup_sec",
                "fld_root_sub",
                "DupDir",
                1_700_000_001,
            ),
            make_file(
                "drv_live",
                "vid_p1",
                "fld_dup_prim",
                "P1.mkv",
                "video/x-matroska",
                2048,
                "md5_p1",
                1_700_000_000,
            ),
            make_file(
                "drv_live",
                "vid_p2",
                "fld_dup_prim",
                "P2.mkv",
                "video/x-matroska",
                2048,
                "md5_p2",
                1_700_000_000,
            ),
            make_file(
                "drv_live",
                "vid_move",
                "fld_dup_sec",
                "Moved.mkv",
                "video/x-matroska",
                2048,
                "md5_mv",
                1_700_000_000,
            ),
            // Identical sibling files
            make_file(
                "drv_live",
                "vid_dup_old",
                "fld_root_sub",
                "Twin.mkv",
                "video/x-matroska",
                4096,
                "md5_twin",
                1_700_000_001,
            ),
            make_file(
                "drv_live",
                "vid_dup_new",
                "fld_root_sub",
                "Twin.mkv",
                "video/x-matroska",
                4096,
                "md5_twin",
                1_700_000_050,
            ),
            // Two folders that appear empty in SQLite: one is truly empty, one has an unsynced cloud child
            make_folder(
                "drv_live",
                "fld_truly_empty",
                "fld_root_sub",
                "TrulyEmpty",
                1_700_000_000,
            ),
            make_folder(
                "drv_live",
                "fld_has_unsynced",
                "fld_root_sub",
                "HasUnsynced",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    // Verify active-job deduplication on spawn_reconcile_drive_duplicates.
    {
        let _active_guard = h.coord.begin_job(
            "drive_dedupe",
            "drv_live",
            "MediaDrive",
            "批量整合去重",
            "testing",
        );
        let started = h
            .coord
            .spawn_reconcile_drive_duplicates(
                "drv_live",
                DriveDedupeOptions {
                    dry_run: false,
                    ..Default::default()
                },
            )
            .await
            .expect("should return Ok(false) when drive_dedupe is already active");
        assert!(!started);
    }

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_live", &opts)
        .await
        .expect("live dedupe should succeed");

    assert!(!report.dry_run);
    assert_eq!(report.dirs_merged, 1);
    assert_eq!(report.children_moved, 1);
    assert_eq!(report.duplicate_dirs_trashed, 1);
    assert_eq!(report.identical_files_trashed, 1);
    assert_eq!(
        report.empty_dirs_trashed, 1,
        "only fld_truly_empty should be trashed; fld_has_unsynced must be spared"
    );
    assert_eq!(
        report.errors.len(),
        1,
        "unsynced live-child folder must record a guardrail skip error, got: {:?}",
        report.errors
    );
    assert!(report.errors[0].contains("HasUnsynced"));

    // Inspect exact PATCH requests sent to mock Google Drive API.
    let patches = h.mock.patch_requests();
    assert!(
        patches.iter().any(|p| {
            p.path == "/drive/v3/files/vid_move"
                && p.query.get("addParents").map(String::as_str) == Some("fld_dup_prim")
                && p.query.get("removeParents").map(String::as_str) == Some("fld_dup_sec")
        }),
        "vid_move must be reparented from fld_dup_sec to fld_dup_prim"
    );
    assert!(
        patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/fld_dup_sec"
                && p.body.as_ref() == Some(&json!({ "trashed": true }))),
        "emptied secondary duplicate folder must be trashed"
    );
    assert!(
        patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/vid_dup_old"
                && p.body.as_ref() == Some(&json!({ "trashed": true }))),
        "older identical sibling must be trashed"
    );
    assert!(
        patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/fld_truly_empty"
                && p.body.as_ref() == Some(&json!({ "trashed": true }))),
        "genuinely empty folder must be trashed"
    );
    assert!(
        !patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/fld_has_unsynced"),
        "folder with live cloud child must NEVER receive a trash PATCH"
    );
}

// ===========================================================================
// 3. Concurrency & lock isolation (`src/engine/locks.rs`)
// ===========================================================================

#[tokio::test]
async fn test_locks_same_drive_incremental_serialized_cross_drive_parallel() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    h.seed_drive("drv_a", "acc1", "tok_a_1").await;
    h.seed_drive("drv_b", "acc1", "tok_b_1").await;

    // Gate only the 1st /drive/v3/changes request (which belongs to drv_a #1).
    let (arrived, proceed) = h.mock.set_changes_gate(1);

    let coord_a1 = h.coord.clone();
    let handle_a1 = tokio::spawn(async move {
        coord_a1
            .run_drive_incremental_sync("drv_a", "TestA1", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("drv_a #1 should reach changes gate");

    // Start drv_a #2 while drv_a #1 holds `drive_incremental_locks["drv_a"]`.
    let coord_a2 = h.coord.clone();
    let mut handle_a2 = tokio::spawn(async move {
        coord_a2
            .run_drive_incremental_sync("drv_a", "TestA2", false)
            .await
    });

    // Meanwhile, drv_b MUST run in parallel without being blocked by drv_a's lock!
    let res_b = tokio::time::timeout(
        Duration::from_secs(3),
        h.coord.run_drive_incremental_sync("drv_b", "TestB", false),
    )
    .await
    .expect("cross-drive incremental sync on drv_b must not block on drv_a")
    .expect("drv_b incremental sync should succeed");
    assert!(res_b.is_empty());

    // Confirm drv_a #2 is still serialized behind drv_a #1 (did not complete or hit /changes).
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle_a2)
            .await
            .is_err(),
        "second incremental sync on drv_a must remain blocked while first holds the drive lock"
    );
    let drv_a_calls_before = h
        .mock
        .recorded_requests()
        .iter()
        .filter(|r| {
            r.path == "/drive/v3/changes"
                && r.query.get("driveId").map(String::as_str) == Some("drv_a")
        })
        .count();
    assert_eq!(
        drv_a_calls_before, 1,
        "drv_a #2 must not call /drive/v3/changes until drv_a #1 releases drive_incremental_locks"
    );

    // Release drv_a #1 -> both drv_a #1 and drv_a #2 complete cleanly in sequence.
    proceed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), handle_a1)
        .await
        .expect("drv_a #1 should complete")
        .expect("drv_a #1 join ok")
        .expect("drv_a #1 ok");
    tokio::time::timeout(Duration::from_secs(5), handle_a2)
        .await
        .expect("drv_a #2 should complete after drv_a #1 releases lock")
        .expect("drv_a #2 join ok")
        .expect("drv_a #2 ok");

    let drv_a_calls_after = h
        .mock
        .recorded_requests()
        .iter()
        .filter(|r| {
            r.path == "/drive/v3/changes"
                && r.query.get("driveId").map(String::as_str) == Some("drv_a")
        })
        .count();
    assert_eq!(drv_a_calls_after, 2);
}

#[tokio::test]
async fn test_locks_maintenance_vs_incremental_isolation() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_iso", "acc1", "tok_iso_1").await;
    h.db.replace_drive_tree(&drv, &[]).await.unwrap();
    h.db.refresh_drive_stats_and_token("drv_iso", "tok_iso_1")
        .await
        .unwrap();

    // Pause `pull_drive_full_tree` mid-flight while it holds `drive_maintenance_locks["drv_iso"]`.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_iso_2"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [drive_folder_json("fld_m", "drv_iso", "Movies")]
    })));
    let (arrived, proceed) = h.mock.set_files_gate(1);

    let coord_pull = h.coord.clone();
    let pull_handle = tokio::spawn(async move { coord_pull.pull_drive_full_tree("drv_iso").await });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("full tree pull should arrive at /drive/v3/files gate");

    // A second maintenance operation (`reconcile_drive_duplicates`) on the same drive MUST block
    // on `drive_maintenance_locks["drv_iso"]` until the full tree pull finishes.
    let coord_dedupe = h.coord.clone();
    let mut dedupe_handle = tokio::spawn(async move {
        coord_dedupe
            .reconcile_drive_duplicates("drv_iso", &DriveDedupeOptions::default())
            .await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut dedupe_handle)
            .await
            .is_err(),
        "maintenance dedupe must serialize behind in-flight full tree pull"
    );

    // Meanwhile, incremental sync on the SAME drive MUST NOT be blocked by `drive_maintenance_locks`!
    let inc_res = tokio::time::timeout(
        Duration::from_secs(3),
        h.coord
            .run_drive_incremental_sync("drv_iso", "WebhookDuringPull", true),
    )
    .await
    .expect("incremental sync must not be blocked by full-tree maintenance lock")
    .expect("dry-run incremental sync during full-tree pull should succeed");
    assert!(inc_res.is_empty());

    // Release full tree pull -> both full tree pull and waiting dedupe complete cleanly.
    proceed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), pull_handle)
        .await
        .expect("pull should finish")
        .expect("pull join ok")
        .expect("pull ok");
    let dedupe_report = tokio::time::timeout(Duration::from_secs(5), dedupe_handle)
        .await
        .expect("waiting dedupe should finish after pull releases maintenance lock")
        .expect("dedupe join ok")
        .expect("dedupe ok");
    assert!(dedupe_report.dry_run);
}

#[tokio::test]
async fn test_locks_clean_release_on_cancellation_and_drop() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    h.seed_drive("drv_cancel_lock", "acc1", "tok_c1").await;
    h.seed_drive("drv_drop_lock", "acc1", "tok_d1").await;

    // Subcase A: Cooperative `JobControl` cancellation wakes a task waiting on `drive_incremental_locks`.
    let (arrived_a, proceed_a) = h.mock.set_changes_gate(1);
    let coord1 = h.coord.clone();
    let holder = tokio::spawn(async move {
        coord1
            .run_drive_incremental_sync("drv_cancel_lock", "Holder", false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), arrived_a.notified())
        .await
        .expect("holder should acquire drive_incremental_locks and reach gate");

    let ctrl = Arc::new(JobControl::new());
    let coord2 = h.coord.clone();
    let ctrl_for_waiter = ctrl.clone();
    let waiter = tokio::spawn(async move {
        coord2
            .run_drive_incremental_sync_with_control(
                "drv_cancel_lock",
                "CancelledWaiter",
                false,
                Some(&ctrl_for_waiter),
            )
            .await
    });

    // Give waiter a brief moment to park on `lock_mutex_cancellable`, then cancel it.
    tokio::time::sleep(Duration::from_millis(50)).await;
    ctrl.cancel();

    let waiter_res = tokio::time::timeout(Duration::from_secs(3), waiter)
        .await
        .expect("cancelled waiter must wake promptly without waiting for holder")
        .expect("waiter join ok");
    assert!(
        waiter_res.is_err(),
        "cancelled waiter should return cancellation Err"
    );

    // Release holder and verify lock is cleanly available for a follow-up sync.
    proceed_a.notify_one();
    tokio::time::timeout(Duration::from_secs(5), holder)
        .await
        .expect("holder should complete")
        .expect("holder join ok")
        .expect("holder ok");

    h.coord
        .run_drive_incremental_sync("drv_cancel_lock", "AfterCancel", false)
        .await
        .expect("follow-up sync after cancellation should succeed");

    // Subcase B: Abrupt task abort / future drop while holding `drive_incremental_locks`
    // must release the lock guard so the next sync proceeds without deadlock.
    let current_changes_calls = h.mock.count_requests("/drive/v3/changes");
    let (arrived_b, _proceed_b) = h.mock.set_changes_gate(current_changes_calls + 1);

    let coord_abort = h.coord.clone();
    let aborted_holder = tokio::spawn(async move {
        let _ = coord_abort
            .run_drive_incremental_sync("drv_drop_lock", "WillAbort", false)
            .await;
    });
    tokio::time::timeout(Duration::from_secs(5), arrived_b.notified())
        .await
        .expect("aborted holder should reach gate while holding lock");

    // Abort and await cancellation (drops the future and its MutexGuard).
    aborted_holder.abort();
    let _ = aborted_holder.await;

    // Next sync on `drv_drop_lock` must acquire the lock immediately and succeed.
    tokio::time::timeout(
        Duration::from_secs(3),
        h.coord
            .run_drive_incremental_sync("drv_drop_lock", "AfterDrop", false),
    )
    .await
    .expect("lock must be released cleanly when holder future is dropped/aborted")
    .expect("sync after holder drop should succeed");
}

#[tokio::test]
async fn test_dedupe_live_child_move_failure_spares_secondary_dir() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_mv_fail", "acc_rw").await;

    h.mock.set_patch_fault(
        "vid_fail",
        MockResponse::err(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "move rejected" } }),
        ),
    );

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder(
                "drv_mv_fail",
                "fld_lib",
                "drv_mv_fail",
                "Lib",
                1_700_000_000,
            ),
            make_folder(
                "drv_mv_fail",
                "fld_prim",
                "fld_lib",
                "DupDir",
                1_700_000_000,
            ),
            make_folder("drv_mv_fail", "fld_sec", "fld_lib", "DupDir", 1_700_000_001),
            make_file(
                "drv_mv_fail",
                "vid_p1",
                "fld_prim",
                "P1.mkv",
                "video/x-matroska",
                4096,
                "md5_p1",
                1_700_000_000,
            ),
            make_file(
                "drv_mv_fail",
                "vid_p2",
                "fld_prim",
                "P2.mkv",
                "video/x-matroska",
                4096,
                "md5_p2",
                1_700_000_000,
            ),
            make_file(
                "drv_mv_fail",
                "vid_p3",
                "fld_prim",
                "P3.mkv",
                "video/x-matroska",
                4096,
                "md5_p3",
                1_700_000_000,
            ),
            make_file(
                "drv_mv_fail",
                "vid_ok",
                "fld_sec",
                "Ok.mkv",
                "video/x-matroska",
                2048,
                "md5_ok",
                1_700_000_000,
            ),
            make_file(
                "drv_mv_fail",
                "vid_fail",
                "fld_sec",
                "Fail.mkv",
                "video/x-matroska",
                2048,
                "md5_fail",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: true,
        dedupe_identical_files: false,
        clean_zero_byte_files: false,
        clean_empty_dirs: true,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_mv_fail", &opts)
        .await
        .expect("live dedupe should complete with recorded move error");

    assert_eq!(report.children_moved, 1);
    assert_eq!(report.duplicate_dirs_trashed, 0);
    assert_eq!(report.dirs_merged, 0);
    assert_eq!(report.empty_dirs_trashed, 0);
    assert!(
        report.errors.iter().any(|e| e.contains("vid_fail")),
        "expected move error for vid_fail, got: {:?}",
        report.errors
    );

    let patches = h.mock.patch_requests();
    assert!(
        !patches.iter().any(|p| p.path == "/drive/v3/files/fld_sec"),
        "secondary dir with failed child move must never be trashed"
    );
}

#[tokio::test]
async fn test_dedupe_live_verify_and_trash_secondary_dir_failure_branches() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_vtrash", "acc_rw").await;

    h.mock.mark_cloud_folder_non_empty("fld_u_sec");
    h.mock.set_live_child_fault(
        "fld_c_sec",
        MockResponse::err(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "live check failed" } }),
        ),
    );
    h.mock.set_patch_fault(
        "fld_t_sec",
        MockResponse::err(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "trash rejected" } }),
        ),
    );

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_vtrash", "fld_lib", "drv_vtrash", "Lib", 1_700_000_000),
            make_folder(
                "drv_vtrash",
                "fld_u_prim",
                "fld_lib",
                "DirUnsynced",
                1_700_000_000,
            ),
            make_folder(
                "drv_vtrash",
                "fld_u_sec",
                "fld_lib",
                "DirUnsynced",
                1_700_000_001,
            ),
            make_file(
                "drv_vtrash",
                "vid_u1",
                "fld_u_prim",
                "U1.mkv",
                "video/x-matroska",
                4096,
                "md5_u1",
                1_700_000_000,
            ),
            make_folder(
                "drv_vtrash",
                "fld_c_prim",
                "fld_lib",
                "DirCheckErr",
                1_700_000_000,
            ),
            make_folder(
                "drv_vtrash",
                "fld_c_sec",
                "fld_lib",
                "DirCheckErr",
                1_700_000_001,
            ),
            make_file(
                "drv_vtrash",
                "vid_c1",
                "fld_c_prim",
                "C1.mkv",
                "video/x-matroska",
                4096,
                "md5_c1",
                1_700_000_000,
            ),
            make_folder(
                "drv_vtrash",
                "fld_t_prim",
                "fld_lib",
                "DirTrashErr",
                1_700_000_000,
            ),
            make_folder(
                "drv_vtrash",
                "fld_t_sec",
                "fld_lib",
                "DirTrashErr",
                1_700_000_001,
            ),
            make_file(
                "drv_vtrash",
                "vid_t1",
                "fld_t_prim",
                "T1.mkv",
                "video/x-matroska",
                4096,
                "md5_t1",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: true,
        dedupe_identical_files: false,
        clean_zero_byte_files: false,
        clean_empty_dirs: true,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_vtrash", &opts)
        .await
        .expect("live dedupe should record verify_and_trash_secondary_dir errors");

    assert_eq!(report.duplicate_dirs_trashed, 0);
    assert_eq!(report.dirs_merged, 0);
    assert_eq!(report.empty_dirs_trashed, 0);
    assert_eq!(report.errors.len(), 3, "got errors: {:?}", report.errors);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("fld_u_sec") && e.contains("未同步子项")),
        "expected unsynced-child branch error for fld_u_sec, got: {:?}",
        report.errors
    );
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("fld_c_sec") && e.contains("校验重复目录")),
        "expected live-check error branch for fld_c_sec, got: {:?}",
        report.errors
    );
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("fld_t_sec") && e.contains("回收已搬空的重复目录")),
        "expected trash-failure branch for fld_t_sec, got: {:?}",
        report.errors
    );

    let patches = h.mock.patch_requests();
    assert!(
        !patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/fld_u_sec"),
        "unsynced secondary dir must not receive trash PATCH"
    );
    assert!(
        !patches
            .iter()
            .any(|p| p.path == "/drive/v3/files/fld_c_sec"),
        "secondary dir with live-child check error must not receive trash PATCH"
    );
    assert_eq!(
        patches
            .iter()
            .filter(|p| p.path == "/drive/v3/files/fld_t_sec"
                && p.body.as_ref() == Some(&json!({ "trashed": true })))
            .count(),
        1,
        "secondary dir passing live check should attempt one trash PATCH"
    );
}

#[tokio::test]
async fn test_dedupe_live_rename_keep_all_and_file_op_errors() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_rename", "acc_rw").await;

    h.mock.set_patch_fault(
        "vid_ren_err",
        MockResponse::err(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "rename rejected" } }),
        ),
    );
    h.mock.set_patch_fault(
        "zero_err",
        MockResponse::err(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "trash rejected" } }),
        ),
    );

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_rename", "fld_lib", "drv_rename", "Lib", 1_700_000_000),
            make_file(
                "drv_rename",
                "vid_keep",
                "fld_lib",
                "Movie.mkv",
                "video/x-matroska",
                10_000,
                "md5_big",
                1_700_000_010,
            ),
            make_file(
                "drv_rename",
                "vid_ren_ok",
                "fld_lib",
                "Movie.mkv",
                "video/x-matroska",
                6_000,
                "md5_mid",
                1_700_000_005,
            ),
            make_file(
                "drv_rename",
                "vid_ren_err",
                "fld_lib",
                "Movie.mkv",
                "video/x-matroska",
                3_000,
                "md5_sml",
                1_700_000_001,
            ),
            make_file(
                "drv_rename",
                "zero_err",
                "fld_lib",
                "empty.nfo",
                "application/octet-stream",
                0,
                "d41d8cd98f00b204e9800998ecf8427e",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: false,
        dedupe_identical_files: true,
        size_mismatch_policy: SizeMismatchPolicy::RenameKeepAll,
        clean_zero_byte_files: true,
        clean_empty_dirs: false,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_rename", &opts)
        .await
        .expect("live dedupe rename should complete");

    assert_eq!(report.mismatch_files_renamed, 1);
    assert_eq!(report.zero_byte_files_trashed, 0);
    assert_eq!(report.errors.len(), 2, "got errors: {:?}", report.errors);
    assert!(report.errors.iter().any(|e| e.contains("vid_ren_err")));
    assert!(report.errors.iter().any(|e| e.contains("zero_err")));

    let patches = h.mock.patch_requests();
    let rename_patch = patches
        .iter()
        .find(|p| p.path == "/drive/v3/files/vid_ren_ok")
        .expect("vid_ren_ok must receive rename PATCH");
    let renamed_to = rename_patch
        .body
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .expect("rename PATCH must carry name field");
    assert!(
        renamed_to.starts_with("Movie") && renamed_to != "Movie.mkv",
        "unexpected renamed filename: {}",
        renamed_to
    );
}

#[tokio::test]
async fn test_dedupe_live_cancel_during_folder_merge_halts_moves_and_trash() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_can_mv", "acc_rw").await;

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_can_mv", "fld_lib", "drv_can_mv", "Lib", 1_700_000_000),
            make_folder("drv_can_mv", "fld_prim", "fld_lib", "DupDir", 1_700_000_000),
            make_folder("drv_can_mv", "fld_sec", "fld_lib", "DupDir", 1_700_000_001),
            make_file(
                "drv_can_mv",
                "vid_p1",
                "fld_prim",
                "P1.mkv",
                "video/x-matroska",
                4096,
                "md5_p1",
                1_700_000_000,
            ),
            make_file(
                "drv_can_mv",
                "vid_p2",
                "fld_prim",
                "P2.mkv",
                "video/x-matroska",
                4096,
                "md5_p2",
                1_700_000_000,
            ),
            make_file(
                "drv_can_mv",
                "vid_m1",
                "fld_sec",
                "M1.mkv",
                "video/x-matroska",
                2048,
                "md5_m1",
                1_700_000_000,
            ),
            make_file(
                "drv_can_mv",
                "vid_m2",
                "fld_sec",
                "M2.mkv",
                "video/x-matroska",
                2048,
                "md5_m2",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    let (arrived, proceed) = h.mock.set_patch_gate(1);
    let ctrl = Arc::new(JobControl::new());
    let coord = h.coord.clone();
    let ctrl_run = ctrl.clone();
    let handle = tokio::spawn(async move {
        let opts = DriveDedupeOptions {
            dry_run: false,
            merge_duplicate_dirs: true,
            dedupe_identical_files: false,
            clean_zero_byte_files: false,
            clean_empty_dirs: true,
            concurrency: 1,
            ..Default::default()
        };
        coord
            .reconcile_drive_duplicates_with_control("drv_can_mv", &opts, Some(ctrl_run.as_ref()))
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("first child move should reach patch gate");
    ctrl.cancel();
    proceed.notify_one();

    let report = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("cancelled dedupe should finish promptly")
        .unwrap()
        .expect("cancelled dedupe should return partial report");

    let patches = h.mock.patch_requests();
    assert_eq!(
        patches.len(),
        1,
        "only first child move should run before cancel"
    );
    assert_eq!(report.duplicate_dirs_trashed, 0);
    assert!(
        !patches.iter().any(|p| p.path == "/drive/v3/files/fld_sec"),
        "secondary dir must never be trashed after cancellation"
    );
}

#[tokio::test]
async fn test_dedupe_live_cancel_during_file_ops_and_empty_dir_pruning() {
    let h = DedupeHarness::new().await;
    let drv_files = h.seed_rw_drive("drv_can_fops", "acc_rw").await;

    h.db.replace_drive_tree(
        &drv_files,
        &[
            make_folder(
                "drv_can_fops",
                "fld_lib",
                "drv_can_fops",
                "Lib",
                1_700_000_000,
            ),
            make_file(
                "drv_can_fops",
                "z1",
                "fld_lib",
                "a.nfo",
                "text/plain",
                0,
                "m1",
                10,
            ),
            make_file(
                "drv_can_fops",
                "z2",
                "fld_lib",
                "b.nfo",
                "text/plain",
                0,
                "m2",
                10,
            ),
            make_file(
                "drv_can_fops",
                "z3",
                "fld_lib",
                "c.nfo",
                "text/plain",
                0,
                "m3",
                10,
            ),
        ],
    )
    .await
    .unwrap();

    let (arrived_f, proceed_f) = h.mock.set_patch_gate(1);
    let ctrl_f = Arc::new(JobControl::new());
    let coord_f = h.coord.clone();
    let ctrl_f_run = ctrl_f.clone();
    let handle_f = tokio::spawn(async move {
        let opts = DriveDedupeOptions {
            dry_run: false,
            merge_duplicate_dirs: false,
            dedupe_identical_files: false,
            clean_zero_byte_files: true,
            clean_empty_dirs: false,
            concurrency: 1,
            ..Default::default()
        };
        coord_f
            .reconcile_drive_duplicates_with_control(
                "drv_can_fops",
                &opts,
                Some(ctrl_f_run.as_ref()),
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived_f.notified())
        .await
        .expect("first file op should reach patch gate");
    ctrl_f.cancel();
    proceed_f.notify_one();

    let report_f = tokio::time::timeout(Duration::from_secs(5), handle_f)
        .await
        .expect("cancelled file-op dedupe should finish")
        .unwrap()
        .expect("cancelled file-op dedupe should return report");
    assert_eq!(report_f.zero_byte_files_trashed, 1);
    assert_eq!(h.mock.patch_requests().len(), 1);

    let h_prune = DedupeHarness::new().await;
    let drv_prune = h_prune.seed_rw_drive("drv_can_prune", "acc_rw").await;
    h_prune
        .db
        .replace_drive_tree(
            &drv_prune,
            &[
                make_folder(
                    "drv_can_prune",
                    "fld_lib",
                    "drv_can_prune",
                    "Lib",
                    1_700_000_000,
                ),
                make_folder("drv_can_prune", "e1", "fld_lib", "E1", 1_700_000_000),
                make_folder("drv_can_prune", "e2", "fld_lib", "E2", 1_700_000_000),
                make_folder("drv_can_prune", "e3", "fld_lib", "E3", 1_700_000_000),
            ],
        )
        .await
        .unwrap();

    let (arrived_p, proceed_p) = h_prune.mock.set_files_gate(1);
    let ctrl_p = Arc::new(JobControl::new());
    let coord_p = h_prune.coord.clone();
    let ctrl_p_run = ctrl_p.clone();
    let handle_p = tokio::spawn(async move {
        let opts = DriveDedupeOptions {
            dry_run: false,
            merge_duplicate_dirs: false,
            dedupe_identical_files: false,
            clean_zero_byte_files: false,
            clean_empty_dirs: true,
            concurrency: 1,
            ..Default::default()
        };
        coord_p
            .reconcile_drive_duplicates_with_control(
                "drv_can_prune",
                &opts,
                Some(ctrl_p_run.as_ref()),
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived_p.notified())
        .await
        .expect("first empty-dir live check should reach files gate");
    ctrl_p.cancel();
    proceed_p.notify_one();

    let report_p = tokio::time::timeout(Duration::from_secs(5), handle_p)
        .await
        .expect("cancelled prune dedupe should finish")
        .unwrap()
        .expect("cancelled prune dedupe should return report");
    assert_eq!(report_p.empty_dirs_trashed, 1);
    assert_eq!(h_prune.mock.patch_requests().len(), 1);
    assert_eq!(h_prune.mock.count_requests("/drive/v3/files"), 1);
}

#[tokio::test]
async fn test_dedupe_post_run_catchup_and_rclone_refresh() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_catchup", "acc_rw").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_1".to_string(),
        name: "MockRclone".to_string(),
        enabled: true,
        host: h.mock.base_url.clone(),
        endpoint: "/vfs/refresh".to_string(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: vec![PathRule {
            from_prefix: "/MediaDrive".to_string(),
            to_prefix: "MediaDrive".to_string(),
        }],
        regex_mappings: Vec::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder(
                "drv_catchup",
                "fld_lib",
                "drv_catchup",
                "Lib",
                1_700_000_000,
            ),
            make_file(
                "drv_catchup",
                "zero_1",
                "fld_lib",
                "empty.nfo",
                "application/octet-stream",
                0,
                "d41d8cd98f00b204e9800998ecf8427e",
                1_700_000_000,
            ),
        ],
    )
    .await
    .unwrap();

    h.mock.push_changes(MockResponse::ok(json!({
        "changes": [
            {
                "fileId": "zero_1",
                "removed": true
            },
            {
                "fileId": "vid_post",
                "removed": false,
                "file": {
                    "id": "vid_post",
                    "driveId": "drv_catchup",
                    "name": "PostCatchup.mkv",
                    "parents": ["fld_lib"],
                    "mimeType": "video/x-matroska",
                    "size": "8192",
                    "md5Checksum": "md5_post",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": false
                }
            }
        ],
        "newStartPageToken": "tok_after_catchup"
    })));

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: false,
        dedupe_identical_files: false,
        clean_zero_byte_files: true,
        clean_empty_dirs: false,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_catchup", &opts)
        .await
        .expect("live dedupe with catchup and rclone should succeed");

    assert_eq!(report.zero_byte_files_trashed, 1);
    assert!(
        report.actions.iter().any(|a| a.kind == "rclone_refresh"),
        "expected rclone_refresh action in report, got: {:?}",
        report.actions
    );
    assert_eq!(h.mock.count_requests("/drive/v3/changes"), 1);
    assert!(h.mock.count_requests("/vfs/refresh") >= 1);

    let updated_drv = h.db.get_drive("drv_catchup").await.unwrap().unwrap();
    assert_eq!(updated_drv.start_page_token, "tok_after_catchup");
    let nodes = h.db.list_all_drive_nodes("drv_catchup").await.unwrap();
    assert!(nodes.iter().any(|n| n.id == "vid_post"));
    assert!(!nodes.iter().any(|n| n.id == "zero_1"));
}

#[tokio::test]
async fn test_dedupe_post_run_shared_drive_bulk_tree_refresh_at_500_ops() {
    let h = DedupeHarness::new().await;
    let drv = h.seed_rw_drive("drv_bulk500", "acc_rw").await;
    let mut acc = h.db.get_account("acc_rw").await.unwrap().unwrap();
    acc.qps_limit = Some(500.0);
    h.db.upsert_account(&acc).await.unwrap();
    assert!(drv.is_team_drive);

    let mut nodes = Vec::with_capacity(501);
    nodes.push(make_folder(
        "drv_bulk500",
        "fld_lib",
        "drv_bulk500",
        "Lib",
        1_700_000_000,
    ));
    for i in 0..500usize {
        nodes.push(make_file(
            "drv_bulk500",
            &format!("z_{:03}", i),
            "fld_lib",
            &format!("empty_{:03}.nfo", i),
            "application/octet-stream",
            0,
            "d41d8cd98f00b204e9800998ecf8427e",
            1_700_000_000,
        ));
    }
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();

    h.mock.set_default_start_page_token("tok_bulk_refreshed");
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_lib", "drv_bulk500", "Lib"),
            drive_video_json("vid_survive", "fld_lib", "Survive.mkv", 4096)
        ]
    })));

    let opts = DriveDedupeOptions {
        dry_run: false,
        merge_duplicate_dirs: false,
        dedupe_identical_files: false,
        clean_zero_byte_files: true,
        clean_empty_dirs: false,
        concurrency: 16,
        allow_over_cap: true,
        ..Default::default()
    };
    let report = h
        .coord
        .reconcile_drive_duplicates("drv_bulk500", &opts)
        .await
        .expect("500-op live dedupe should succeed and run bulk tree refresh");

    assert_eq!(report.zero_byte_files_trashed, 500);
    assert_eq!(h.mock.patch_requests().len(), 500);
    assert!(
        h.mock.count_requests("/drive/v3/changes/startPageToken") >= 1,
        "bulk tree refresh must fetch a fresh startPageToken"
    );
    assert!(
        h.mock.count_requests("/drive/v3/files") >= 1,
        "bulk tree refresh must pull /drive/v3/files"
    );
    let changes_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/drive/v3/changes")
        .collect();
    assert!(
        changes_reqs
            .iter()
            .all(|r| r.query.get("pageToken").map(String::as_str) == Some("tok_bulk_refreshed")),
        "500+ ops on Shared Drive should use bulk tree refresh Phase 1b window catchup instead of DedupeCatchup from tok_1, got: {:?}",
        changes_reqs
    );

    let updated_drv = h.db.get_drive("drv_bulk500").await.unwrap().unwrap();
    assert_eq!(updated_drv.start_page_token, "tok_bulk_refreshed");
    let refreshed_nodes = h.db.list_all_drive_nodes("drv_bulk500").await.unwrap();
    assert!(refreshed_nodes.iter().any(|n| n.id == "vid_survive"));
}

#[tokio::test]
async fn test_dedupe_wal_snapshot_does_not_block_drive_lock_but_serializes_maintenance_lock() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_wal_iso", "acc1", "tok_wal_1").await;
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder("drv_wal_iso", "d_media", "drv_wal_iso", "Media", 10),
            make_folder("drv_wal_iso", "d_target", "d_media", "Target", 10),
            make_file(
                "drv_wal_iso",
                "f_dup1",
                "d_target",
                "ep01.mkv",
                "video/x-matroska",
                1024,
                "md5_ep01",
                10,
            ),
            make_file(
                "drv_wal_iso",
                "f_dup2",
                "d_target",
                "ep01.mkv",
                "video/x-matroska",
                1024,
                "md5_ep01",
                20,
            ),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_wal_iso", "tok_wal_1")
        .await
        .unwrap();

    // Pause incremental sync mid-flight while it holds `lock_for_drive("drv_wal_iso")`.
    let (inc_arrived, inc_proceed) = h.mock.set_changes_gate(1);
    let coord_inc = h.coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_inc
            .run_drive_incremental_sync("drv_wal_iso", "HoldDriveLock", false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), inc_arrived.notified())
        .await
        .expect("incremental sync should reach /drive/v3/changes gate while holding drive lock");

    // Both full-drive dry-run and scoped dry-run snapshots must complete without blocking on `lock_for_drive`.
    let scoped_opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/Media/Target".into(),
        ..Default::default()
    };
    let scoped_report = tokio::time::timeout(
        Duration::from_secs(3),
        h.coord
            .reconcile_drive_duplicates("drv_wal_iso", &scoped_opts),
    )
    .await
    .expect("scoped dry-run dedupe must not block on lock_for_drive")
    .expect("scoped dry-run dedupe should succeed");
    assert_eq!(scoped_report.identical_files_trashed, 1);

    let full_dry_report = tokio::time::timeout(
        Duration::from_secs(3),
        h.coord
            .reconcile_drive_duplicates("drv_wal_iso", &DriveDedupeOptions::default()),
    )
    .await
    .expect("full dry-run dedupe must not block on lock_for_drive")
    .expect("full dry-run dedupe should succeed");
    assert_eq!(full_dry_report.identical_files_trashed, 1);

    // Release incremental sync so it finishes cleanly.
    inc_proceed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync should finish")
        .expect("incremental sync join ok")
        .expect("incremental sync ok");

    // Verify scoped dedupe still serializes on `maintenance_lock_for_drive`.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_wal_2"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("d_media", "drv_wal_iso", "Media"),
            drive_folder_json("d_target", "d_media", "Target"),
            drive_video_json("f_dup1", "d_target", "ep01.mkv", 1024),
            drive_video_json("f_dup2", "d_target", "ep01.mkv", 1024)
        ]
    })));
    let (pull_arrived, pull_proceed) = h.mock.set_files_gate(1);
    let coord_pull = h.coord.clone();
    let pull_handle =
        tokio::spawn(async move { coord_pull.pull_drive_full_tree("drv_wal_iso").await });
    tokio::time::timeout(Duration::from_secs(5), pull_arrived.notified())
        .await
        .expect("full tree pull should arrive at /drive/v3/files gate");

    let coord_scoped = h.coord.clone();
    let mut scoped_waiter = tokio::spawn(async move {
        coord_scoped
            .reconcile_drive_duplicates("drv_wal_iso", &scoped_opts)
            .await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut scoped_waiter)
            .await
            .is_err(),
        "scoped dedupe must still serialize behind maintenance_lock_for_drive"
    );

    pull_proceed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), pull_handle)
        .await
        .expect("full tree pull should finish")
        .expect("pull join ok")
        .expect("pull ok");

    let awaited_report = tokio::time::timeout(Duration::from_secs(5), scoped_waiter)
        .await
        .expect("waiting scoped dedupe should complete after maintenance lock release")
        .expect("scoped dedupe join ok")
        .expect("scoped dedupe ok");
    assert!(awaited_report.dry_run);
}
