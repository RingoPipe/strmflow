mod common;

use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use serde_json::json;
use strmflow::models::{CloudNode, EmbyServerConfig, PathRule, RcloneTarget, SyncTriggerMode};

#[tokio::test]
async fn test_incremental_sync_create_rename_delete_and_downstream_dispatch() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv_init = h.seed_drive("drv1", "acc1", "tok_1").await;
    h.seed_task("task1", "drv1", "/MediaDrive/Movies").await;

    // Configure local mock Emby & Rclone targets to verify IntegrationDispatcher HTTP calls.
    let mut cfg = h.db.load_config().unwrap();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby1".to_string(),
        name: "MockEmby".to_string(),
        server_type: strmflow::models::MediaServerType::Emby,
        enabled: true,
        host: h.mock.base_url.clone(),
        public_host: String::new(),
        api_key: "test_api_key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: false,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: h.strm_dir.to_string_lossy().to_string(),
            to_prefix: "/media".to_string(),
        }],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".to_string(),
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
            to_prefix: "/mnt/gdrive".to_string(),
        }],
        regex_mappings: Vec::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    // Seed initial directory tree in SQLite and corresponding local STRM on disk.
    h.db.replace_drive_tree(
        &drv_init,
        &[
            CloudNode {
                id: "fld_movies".to_string(),
                drive_id: "drv1".to_string(),
                parent_id: "drv1".to_string(),
                name: "Movies".to_string(),
                mime_type: "application/vnd.google-apps.folder".to_string(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_a".to_string(),
                drive_id: "drv1".to_string(),
                parent_id: "fld_movies".to_string(),
                name: "Alpha.mkv".to_string(),
                mime_type: "video/x-matroska".to_string(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5_a".to_string(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    let alpha_strm = h.strm_dir.join("Alpha.strm");
    std::fs::write(
        &alpha_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Alpha.mkv",
    )
    .unwrap();

    // Script incremental batch 1: create Beta.mkv + rename Alpha.mkv -> Alpha_Renamed.mkv.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_2",
        "changes": [
            {
                "fileId": "vid_b",
                "removed": false,
                "file": drive_video_json("vid_b", "fld_movies", "Beta.mkv", 2048)
            },
            {
                "fileId": "vid_a",
                "removed": false,
                "file": drive_video_json("vid_a", "fld_movies", "Alpha_Renamed.mkv", 1024)
            }
        ]
    })));

    let results = h
        .coord
        .run_drive_incremental_sync("drv1", "TestInc", false)
        .await
        .expect("incremental sync batch 1 should succeed");
    assert_eq!(results.len(), 1);
    assert!(
        h.strm_dir.join("Beta.strm").exists(),
        "Beta.strm must be created"
    );
    assert!(
        h.strm_dir.join("Alpha_Renamed.strm").exists(),
        "Alpha_Renamed.strm must be created"
    );
    assert!(
        !alpha_strm.exists(),
        "Old Alpha.strm must be removed on rename"
    );

    let drv = h.db.get_drive("drv1").await.unwrap().unwrap();
    assert_eq!(drv.start_page_token, "tok_2");

    // Verify downstream Emby and Rclone notifications were dispatched to the local mock server.
    assert!(
        h.mock.count_requests("/emby/Library/Media/Updated") >= 1,
        "Emby Media/Updated should be called after incremental sync"
    );
    assert!(
        h.mock.count_requests("/vfs/refresh") >= 1,
        "Rclone /vfs/refresh should be called after incremental sync"
    );

    // Script incremental batch 2: delete Beta.mkv.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_3",
        "changes": [
            {
                "fileId": "vid_b",
                "removed": true
            }
        ]
    })));

    let results2 = h
        .coord
        .run_drive_incremental_sync("drv1", "TestIncDelete", false)
        .await
        .expect("incremental sync batch 2 should succeed");
    assert_eq!(results2.len(), 1);
    assert_eq!(results2[0].strm_deleted, 1);
    assert!(
        !h.strm_dir.join("Beta.strm").exists(),
        "Beta.strm must be deleted when removed in Drive changes"
    );
    assert!(
        h.strm_dir.join("Alpha_Renamed.strm").exists(),
        "Alpha_Renamed.strm must remain intact"
    );
    let drv_after = h.db.get_drive("drv1").await.unwrap().unwrap();
    assert_eq!(drv_after.start_page_token, "tok_3");
}

#[tokio::test]
async fn test_incremental_backlog_overflow_triggers_full_tree_rebuild_and_reconcile() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv_ovf = h.seed_drive("drv_ovf", "acc1", "tok_old").await;
    h.seed_task("task_ovf", "drv_ovf", "/MediaDrive/Movies")
        .await;

    // Seed stale local tree + stale STRM file that should be reconciled away after full rebuild.
    h.db.replace_drive_tree(
        &drv_ovf,
        &[
            CloudNode {
                id: "fld_movies".to_string(),
                drive_id: "drv_ovf".to_string(),
                parent_id: "drv_ovf".to_string(),
                name: "Movies".to_string(),
                mime_type: "application/vnd.google-apps.folder".to_string(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_stale".to_string(),
                drive_id: "drv_ovf".to_string(),
                parent_id: "fld_movies".to_string(),
                name: "Stale.mkv".to_string(),
                mime_type: "video/x-matroska".to_string(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5_stale".to_string(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    let stale_strm = h.strm_dir.join("Stale.strm");
    std::fs::write(
        &stale_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale.mkv",
    )
    .unwrap();

    // Script 21 pages of changes (exceeding max_inc_pages = 20) to trigger INCREMENTAL_BACKLOG_OVERFLOW.
    for p in 1..=21 {
        h.mock.push_changes(MockResponse::ok(json!({
            "nextPageToken": format!("page_{}", p + 1),
            "changes": []
        })));
    }

    // Script the full tree rebuild response (startPageToken + files listing).
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_rebuilt_ovf"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_movies", "drv_ovf", "Movies"),
            drive_video_json("vid_fresh", "fld_movies", "FreshAfterOverflow.mkv", 4096)
        ]
    })));
    // Follow-up catch-up delta during two-phase tree pull returns empty changes.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_rebuilt_ovf",
        "changes": []
    })));

    let reconciled = h
        .coord
        .run_drive_incremental_sync("drv_ovf", "TestOverflow", false)
        .await
        .expect("overflow fallback should rebuild tree and reconcile tasks");

    assert_eq!(reconciled.len(), 1);
    assert!(
        h.mock.count_requests("/drive/v3/files") >= 1,
        "Full tree rebuild must call GET /drive/v3/files"
    );
    assert!(
        h.strm_dir.join("FreshAfterOverflow.strm").exists(),
        "FreshAfterOverflow.strm must be generated after overflow rebuild"
    );
    assert!(
        !stale_strm.exists(),
        "Stale.strm must be cleaned up by task reconciliation after overflow rebuild"
    );
    let drv = h.db.get_drive("drv_ovf").await.unwrap().unwrap();
    assert_eq!(drv.start_page_token, "tok_rebuilt_ovf");
}

#[tokio::test]
async fn test_expired_page_token_http_400_and_410_triggers_full_tree_rebuild_and_reconcile() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    for (label, drive_id, task_id, status, err_msg, healed_token, movie_name) in [
        (
            "http_410",
            "drv_exp_410",
            "task_exp_410",
            axum::http::StatusCode::GONE,
            "pageToken expired",
            "tok_healed_410",
            "Healed410.mkv",
        ),
        (
            "http_400",
            "drv_exp_400",
            "task_exp_400",
            axum::http::StatusCode::BAD_REQUEST,
            "Invalid Value: pageToken",
            "tok_healed_400",
            "Healed400.mkv",
        ),
    ] {
        h.mock.clear_requests();
        let sub_strm_dir = h.strm_dir.join(label);
        std::fs::create_dir_all(&sub_strm_dir).unwrap();

        let drv_exp = h.seed_drive(drive_id, "acc1", "tok_expired").await;
        let mut task = h.seed_task(task_id, drive_id, "/MediaDrive/Movies").await;
        task.strm_output_dir = sub_strm_dir.to_string_lossy().to_string();
        h.db.upsert_task(&task).await.unwrap();

        // Pre-populate an existing tree (total_nodes > 0) so FullTree attempts PreTreeSyncCatchup.
        h.db.replace_drive_tree(
            &drv_exp,
            &[
                CloudNode {
                    id: format!("fld_movies_{}", label),
                    drive_id: drive_id.to_string(),
                    parent_id: drive_id.to_string(),
                    name: "Movies".to_string(),
                    mime_type: "application/vnd.google-apps.folder".to_string(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 1_700_000_000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                CloudNode {
                    id: format!("vid_old_{}", label),
                    drive_id: drive_id.to_string(),
                    parent_id: format!("fld_movies_{}", label),
                    name: "Old.mkv".to_string(),
                    mime_type: "video/x-matroska".to_string(),
                    is_dir: false,
                    size: 512,
                    md5_checksum: "md5_old".to_string(),
                    modified_time: 1_700_000_000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
            ],
        )
        .await
        .unwrap();
        h.db.refresh_drive_stats_and_token(drive_id, "tok_expired")
            .await
            .unwrap();
        let old_strm = sub_strm_dir.join("Old.strm");
        std::fs::write(
            &old_strm,
            "http://127.0.0.1:5244/d/MediaDrive/Movies/Old.mkv",
        )
        .unwrap();

        // PreTreeSyncCatchup hits expired pageToken error (410 or 400).
        h.mock.push_changes(MockResponse::err(
            status,
            json!({ "error": { "code": status.as_u16(), "message": err_msg } }),
        ));

        // Self-healing full tree rebuild fetches new startPageToken and files listing.
        h.mock.push_start_page_token(MockResponse::ok(json!({
            "startPageToken": healed_token
        })));
        let fld_id = format!("fld_movies_{}", label);
        h.mock.push_files(MockResponse::ok(json!({
            "files": [
                drive_folder_json(&fld_id, drive_id, "Movies"),
                drive_video_json(&format!("vid_healed_{}", label), &fld_id, movie_name, 8192)
            ]
        })));
        h.mock.push_changes(MockResponse::ok(json!({
            "newStartPageToken": healed_token,
            "changes": []
        })));

        let stats = h
            .coord
            .run_task_full_sync(task_id, SyncTriggerMode::FullTree, false, false)
            .await
            .unwrap_or_else(|e| panic!("{} fallback failed: {}", label, e));

        assert_eq!(
            stats.strm_created, 1,
            "{}: should create healed STRM",
            label
        );
        assert_eq!(stats.strm_deleted, 1, "{}: should delete stale STRM", label);
        assert!(
            h.mock.count_requests("/drive/v3/files") >= 1,
            "{}: must trigger full tree rebuild via /drive/v3/files",
            label
        );
        let expected_strm =
            sub_strm_dir.join(movie_name.trim_end_matches(".mkv").to_string() + ".strm");
        assert!(expected_strm.exists(), "{}: healed STRM must exist", label);
        assert!(!old_strm.exists(), "{}: stale STRM must be removed", label);
        let drv = h.db.get_drive(drive_id).await.unwrap().unwrap();
        assert_eq!(drv.start_page_token, healed_token);
    }
}
