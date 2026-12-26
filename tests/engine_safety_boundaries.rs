mod common;

use axum::http::StatusCode;
use chrono::Utc;
use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;
use strmflow::engine::renew_drive_watch_channel;
use strmflow::models::{
    CloudNode, CloudStatusRule, OutboundWebhookConfig, SyncTriggerMode, WebhookFormat,
};
use tempfile::TempDir;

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

fn make_video_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    size: i64,
    md5: &str,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: "video/x-matroska".to_string(),
        is_dir: false,
        size,
        md5_checksum: md5.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

// Full-sync deletion circuit breaker and approve_pending_batch.

#[tokio::test]
async fn test_full_sync_circuit_breaker_thresholds_and_approve_pending_batch() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_fs_cb", "acc1", "tok_cb0").await;
    let mut task = h
        .seed_task("task_fs_cb", "drv_fs_cb", "/MediaDrive/Movies")
        .await;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.95;
    h.db.upsert_task(&task).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_fs_cb", "drv_fs_cb", "Movies"),
            make_video_node(
                "vid_keep",
                "drv_fs_cb",
                "fld_movies",
                "Keep.mkv",
                1024,
                "m1",
            ),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_fs_cb", "tok_cb0")
        .await
        .unwrap();

    // Seed 1 valid STRM and 3 stale STRMs on disk (3 > max_delete_count 2).
    let keep_strm = h.strm_dir.join("Keep.strm");
    let stale1 = h.strm_dir.join("Stale1.strm");
    let stale2 = h.strm_dir.join("Stale2.strm");
    let stale3 = h.strm_dir.join("Stale3.strm");
    std::fs::write(
        &keep_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Keep.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale1,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale1.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale2,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale2.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale3,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale3.mkv",
    )
    .unwrap();

    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_cb0",
        "changes": []
    })));
    let stats_count = h
        .coord
        .run_task_full_sync("task_fs_cb", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("full sync tripping max_delete_count should return stats");
    assert!(
        stats_count.circuit_breaker_triggered,
        "stale_strms=3 > max_delete_count=2 must trip circuit breaker"
    );
    assert_eq!(stats_count.strm_deleted, 0);
    let batch_id = stats_count
        .pending_approval_id
        .clone()
        .expect("pending_approval_id must be populated");

    // Stale STRMs must remain preserved on disk until explicit operator approval.
    assert!(keep_strm.exists());
    assert!(stale1.exists());
    assert!(stale2.exists());
    assert!(stale3.exists());

    let batch =
        h.db.get_pending_approval(&batch_id)
            .await
            .unwrap()
            .expect("PendingApprovalBatch must be persisted");
    assert_eq!(batch.delete_strm_paths.len(), 3);

    // Operator approves pending batch -> stale STRMs deleted, Keep.strm preserved.
    let approved = h
        .coord
        .approve_pending_batch(&batch_id)
        .await
        .expect("approve_pending_batch should succeed");
    assert_eq!(approved.strm_deleted, 3);
    assert!(keep_strm.exists());
    assert!(!stale1.exists());
    assert!(!stale2.exists());
    assert!(!stale3.exists());
    assert!(h
        .db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .is_none());

    // Now verify max_delete_ratio threshold (high count cap, low ratio cap).
    // should_trigger_circuit_breaker evaluates ratio when total_existing >= 100 and net_deletes >= min(50, max_delete_count).
    task.max_delete_count = 100;
    task.max_delete_ratio = 0.4;
    h.db.upsert_task(&task).await.unwrap();

    let mut ratio_nodes = vec![make_folder_node(
        "fld_movies",
        "drv_fs_cb",
        "drv_fs_cb",
        "Movies",
    )];
    for i in 0..50 {
        let name = format!("Live{:03}.mkv", i);
        ratio_nodes.push(make_video_node(
            &format!("vid_live_{}", i),
            "drv_fs_cb",
            "fld_movies",
            &name,
            1024,
            &format!("ml_{}", i),
        ));
        std::fs::write(
            h.strm_dir.join(format!("Live{:03}.strm", i)),
            format!("http://127.0.0.1:5244/d/MediaDrive/Movies/{}", name),
        )
        .unwrap();
    }
    h.db.replace_drive_tree(&drv, &ratio_nodes).await.unwrap();
    h.db.refresh_drive_stats_and_token("drv_fs_cb", "tok_cb0")
        .await
        .unwrap();

    let mut ratio_stale_paths = Vec::new();
    for i in 0..55 {
        let p = h.strm_dir.join(format!("RatioStale{:03}.strm", i));
        std::fs::write(
            &p,
            format!(
                "http://127.0.0.1:5244/d/MediaDrive/Movies/RatioStale{:03}.mkv",
                i
            ),
        )
        .unwrap();
        ratio_stale_paths.push(p);
    }

    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_cb0",
        "changes": []
    })));
    let stats_ratio = h
        .coord
        .run_task_full_sync("task_fs_cb", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("full sync tripping max_delete_ratio should return stats");
    assert!(
        stats_ratio.circuit_breaker_triggered,
        "56/106 > max_delete_ratio=0.4 must trip circuit breaker"
    );
    let ratio_batch_id = stats_ratio
        .pending_approval_id
        .clone()
        .expect("ratio batch id must be populated");
    assert!(ratio_stale_paths.iter().all(|p| p.exists()));

    let approved_ratio = h
        .coord
        .approve_pending_batch(&ratio_batch_id)
        .await
        .expect("approve ratio batch should succeed");
    assert_eq!(approved_ratio.strm_deleted, 56);
    assert!(ratio_stale_paths.iter().all(|p| !p.exists()));
    assert!(h.strm_dir.join("Live000.strm").exists());
}

#[tokio::test]
async fn test_full_sync_circuit_breaker_dry_run_and_cancellation_bypass() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_fs_byp", "acc1", "tok_byp0").await;
    let mut task = h
        .seed_task("task_fs_byp", "drv_fs_byp", "/MediaDrive/Movies")
        .await;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 1;
    task.max_delete_ratio = 0.1;
    h.db.upsert_task(&task).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_fs_byp", "drv_fs_byp", "Movies"),
            make_video_node(
                "vid_keep",
                "drv_fs_byp",
                "fld_movies",
                "Keep.mkv",
                1024,
                "m1",
            ),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_fs_byp", "tok_byp0")
        .await
        .unwrap();

    let keep_strm = h.strm_dir.join("Keep.strm");
    let stale1 = h.strm_dir.join("Stale1.strm");
    let stale2 = h.strm_dir.join("Stale2.strm");
    let stale3 = h.strm_dir.join("Stale3.strm");
    std::fs::write(
        &keep_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Keep.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale1,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale1.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale2,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale2.mkv",
    )
    .unwrap();
    std::fs::write(
        &stale3,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/Stale3.mkv",
    )
    .unwrap();

    // Case A: dry_run = true must bypass circuit breaker (no PendingApprovalBatch saved, disk untouched).
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_byp0",
        "changes": []
    })));
    let dry_stats = h
        .coord
        .run_task_full_sync("task_fs_byp", SyncTriggerMode::FullTree, false, true)
        .await
        .expect("dry_run full sync should succeed");
    assert!(
        !dry_stats.circuit_breaker_triggered,
        "dry_run must bypass circuit breaker"
    );
    assert!(dry_stats.pending_approval_id.is_none());
    assert!(
        h.db.list_pending_approvals().await.unwrap().is_empty(),
        "dry_run must not persist any PendingApprovalBatch"
    );
    assert!(stale1.exists() && stale2.exists() && stale3.exists());

    // Case B: pre-lock cancellation during PreTreeSyncCatchup must bail at lock acquisition
    // with a cancellation error without persisting any PendingApprovalBatch or deleting STRMs.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_byp0",
        "changes": []
    })));
    let (arrived, proceed) = h.mock.set_changes_gate(2);

    let coord = h.coord.clone();
    let handle = tokio::spawn(async move {
        coord
            .run_task_full_sync("task_fs_byp", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("PreTreeSyncCatchup should reach changes gate");
    let active = h.coord.list_active_jobs();
    let task_job = active
        .iter()
        .find(|j| j.kind == "task_sync")
        .expect("task_sync job must be active");
    h.coord.cancel_job(&task_job.id).unwrap();
    proceed.notify_one();

    let cancel_res = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("cancelled full sync should terminate promptly")
        .expect("task should not panic");
    let cancel_err = cancel_res.expect_err(
        "pre-lock cancellation during PreTreeSyncCatchup must fail at lock_for_strm_dirs_cancellable",
    );
    assert!(
        cancel_err.to_string().contains("已取消"),
        "expected cancellation error message, got: {cancel_err}"
    );
    assert!(
        h.db.list_pending_approvals().await.unwrap().is_empty(),
        "pre-lock cancelled full sync must not persist PendingApprovalBatch"
    );
    assert!(stale1.exists() && stale2.exists() && stale3.exists());

    // Case C: in-body cancellation after strm_dir_locks is acquired (during metadata download)
    // must set state.was_cancelled = true, skip orphan cleanup/circuit breaker, and return Ok(stats).
    task.download_missing_meta = true;
    task.num_threads = 1;
    h.db.upsert_task(&task).await.unwrap();
    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_fs_byp", "drv_fs_byp", "Movies"),
            make_video_node(
                "vid_keep",
                "drv_fs_byp",
                "fld_movies",
                "Keep.mkv",
                1024,
                "m1",
            ),
            CloudNode {
                id: "meta_cancel_1".to_string(),
                drive_id: "drv_fs_byp".to_string(),
                parent_id: "fld_movies".to_string(),
                name: "Meta1.nfo".to_string(),
                mime_type: "text/xml".to_string(),
                is_dir: false,
                size: 32,
                md5_checksum: "md5_meta_1".to_string(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "meta_cancel_2".to_string(),
                drive_id: "drv_fs_byp".to_string(),
                parent_id: "fld_movies".to_string(),
                name: "Meta2.nfo".to_string(),
                mime_type: "text/xml".to_string(),
                is_dir: false,
                size: 32,
                md5_checksum: "md5_meta_2".to_string(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_fs_byp", "tok_byp0")
        .await
        .unwrap();
    h.mock
        .set_file_by_id("meta_cancel_1", MockResponse::ok(json!({"nfo": 1})));
    h.mock
        .set_file_by_id("meta_cancel_2", MockResponse::ok(json!({"nfo": 2})));
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_byp0",
        "changes": []
    })));
    let (dl_arrived, dl_proceed) = h.mock.set_file_by_id_gate(1);

    let coord2 = h.coord.clone();
    let handle2 = tokio::spawn(async move {
        coord2
            .run_task_full_sync("task_fs_byp", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_arrived.notified())
        .await
        .expect("in-body metadata download should reach file_by_id gate");
    let active2 = h.coord.list_active_jobs();
    let task_job2 = active2
        .iter()
        .find(|j| j.kind == "task_sync")
        .expect("task_sync job must be active during metadata download");
    h.coord.cancel_job(&task_job2.id).unwrap();
    dl_proceed.notify_one();

    let in_body_stats = tokio::time::timeout(Duration::from_secs(5), handle2)
        .await
        .expect("in-body cancelled full sync should terminate promptly")
        .expect("task should not panic")
        .expect("in-body cancelled full sync should return Ok(stats)");
    assert!(
        !in_body_stats.circuit_breaker_triggered,
        "in-body cancelled full sync must bypass circuit breaker"
    );
    assert!(in_body_stats.pending_approval_id.is_none());
    assert_eq!(in_body_stats.strm_deleted, 0);
    assert!(
        in_body_stats
            .sample_actions
            .iter()
            .any(|action| action.contains("[已手动停止]")),
        "expected cancelled orphan-skip notice in sample_actions, got: {:?}",
        in_body_stats.sample_actions
    );
    assert!(
        h.db.list_pending_approvals().await.unwrap().is_empty(),
        "in-body cancelled full sync must not persist PendingApprovalBatch"
    );
    assert!(stale1.exists() && stale2.exists() && stale3.exists());
}

// Four-quadrant directory moves and duplicate sibling directory rename guard.

#[tokio::test]
async fn test_incremental_directory_moves_four_quadrants_and_sibling_guard() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_dirs", "acc1", "tok_d0").await;
    h.seed_task("task_dirs", "drv_dirs", "/MediaDrive/Movies")
        .await;

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_dirs", "drv_dirs", "Movies"),
            make_folder_node("fld_outside", "drv_dirs", "drv_dirs", "Outside"),
            // (None, Some): starts outside scope, will move into Movies
            make_folder_node("fld_enter", "drv_dirs", "fld_outside", "EnterDir"),
            make_video_node(
                "vid_enter",
                "drv_dirs",
                "fld_enter",
                "EnterEp.mkv",
                2048,
                "m_e",
            ),
            // (Some, None): starts inside scope, will move out to Outside
            make_folder_node("fld_leave", "drv_dirs", "fld_movies", "LeaveDir"),
            make_video_node(
                "vid_leave",
                "drv_dirs",
                "fld_leave",
                "LeaveEp.mkv",
                2048,
                "m_l",
            ),
            // (Some, Some) without sibling: renames RenameOld -> RenameNew inside Movies
            make_folder_node("fld_rename", "drv_dirs", "fld_movies", "RenameOld"),
            make_video_node(
                "vid_rename",
                "drv_dirs",
                "fld_rename",
                "RenameEp.mkv",
                2048,
                "m_r",
            ),
            // (Some, Some) WITH surviving sibling: two folders named SharedDir in Movies
            make_folder_node("fld_dup_a", "drv_dirs", "fld_movies", "SharedDir"),
            make_video_node(
                "vid_dup_a",
                "drv_dirs",
                "fld_dup_a",
                "DupA.mkv",
                2048,
                "m_da",
            ),
            make_folder_node("fld_dup_b", "drv_dirs", "fld_movies", "SharedDir"),
            make_video_node(
                "vid_dup_b",
                "drv_dirs",
                "fld_dup_b",
                "DupB.mkv",
                2048,
                "m_db",
            ),
            // (None, None): stays outside scope on rename
            make_folder_node("fld_noop", "drv_dirs", "fld_outside", "NoopOld"),
            make_video_node(
                "vid_noop",
                "drv_dirs",
                "fld_noop",
                "NoopEp.mkv",
                2048,
                "m_n",
            ),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_dirs", "tok_d0")
        .await
        .unwrap();

    // Seed pre-existing local STRMs for in-scope folders.
    let leave_dir = h.strm_dir.join("LeaveDir");
    let rename_old_dir = h.strm_dir.join("RenameOld");
    let shared_dir = h.strm_dir.join("SharedDir");
    std::fs::create_dir_all(&leave_dir).unwrap();
    std::fs::create_dir_all(&rename_old_dir).unwrap();
    std::fs::create_dir_all(&shared_dir).unwrap();
    std::fs::write(leave_dir.join("LeaveEp.strm"), "url_leave").unwrap();
    std::fs::write(rename_old_dir.join("RenameEp.strm"), "url_rename").unwrap();
    std::fs::write(shared_dir.join("DupA.strm"), "url_dupa").unwrap();
    std::fs::write(shared_dir.join("DupB.strm"), "url_dupb").unwrap();

    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_d1",
        "changes": [
            {
                "fileId": "fld_enter",
                "removed": false,
                "file": drive_folder_json("fld_enter", "fld_movies", "EnterDir")
            },
            {
                "fileId": "fld_leave",
                "removed": false,
                "file": drive_folder_json("fld_leave", "fld_outside", "LeaveDir")
            },
            {
                "fileId": "fld_rename",
                "removed": false,
                "file": drive_folder_json("fld_rename", "fld_movies", "RenameNew")
            },
            {
                "fileId": "fld_dup_a",
                "removed": false,
                "file": drive_folder_json("fld_dup_a", "fld_movies", "SharedDirRenamed")
            },
            {
                "fileId": "fld_noop",
                "removed": false,
                "file": drive_folder_json("fld_noop", "fld_outside", "NoopNew")
            }
        ]
    })));

    let reports = h
        .coord
        .run_drive_incremental_sync("drv_dirs", "TestDirQuadrants", false)
        .await
        .expect("four-quadrant directory move sync should succeed");
    assert_eq!(reports.len(), 1);
    let rep = &reports[0];

    // (None, Some) entering scope creates local subfolder and descendant STRM.
    assert!(
        h.strm_dir.join("EnterDir").join("EnterEp.strm").exists(),
        "(None, Some) must create EnterDir/EnterEp.strm"
    );

    // (Some, None) leaving scope removes local subfolder and descendant STRM.
    assert!(
        !leave_dir.exists(),
        "(Some, None) must remove LeaveDir when moved out of scope"
    );

    // (Some, Some) without sibling removes old folder and creates new folder + STRM.
    assert!(
        !rename_old_dir.exists(),
        "(Some, Some) without sibling must remove RenameOld"
    );
    assert!(
        h.strm_dir.join("RenameNew").join("RenameEp.strm").exists(),
        "(Some, Some) without sibling must create RenameNew/RenameEp.strm"
    );

    // (Some, Some) with surviving sibling spares old folder and populates new folder.
    assert!(
        shared_dir.exists() && shared_dir.join("DupB.strm").exists(),
        "surviving sibling must preserve old SharedDir and DupB.strm"
    );
    assert!(
        h.strm_dir
            .join("SharedDirRenamed")
            .join("DupA.strm")
            .exists(),
        "renamed duplicate directory must create SharedDirRenamed/DupA.strm"
    );
    assert_eq!(
        rep.duplicate_siblings_spared, 1,
        "duplicate_siblings_spared must increment for spared directory rename"
    );
    assert!(
        rep.sample_actions.iter().any(|s| s.contains("同名保护")),
        "sample_actions should record sibling protection: {:?}",
        rep.sample_actions
    );

    // (None, None) out-of-scope move is a no-op locally.
    assert!(!h.strm_dir.join("NoopOld").exists());
    assert!(!h.strm_dir.join("NoopNew").exists());
}

// In-place wash_upgrade: STRM refresh, stream cache purge, and downstream event.

#[tokio::test]
async fn test_incremental_wash_upgrade_refreshes_strm_clears_cache_and_emits_event() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_wash", "acc1", "tok_w0").await;
    h.seed_task("task_wash", "drv_wash", "/MediaDrive/Movies")
        .await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_wash".to_string(),
        name: "WashCapture".to_string(),
        enabled: true,
        url: h.mock.outbound_webhook_url(),
        timeout_seconds: 10,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_wash", "drv_wash", "Movies"),
            make_video_node(
                "vid_wash",
                "drv_wash",
                "fld_movies",
                "Avatar.mkv",
                1000,
                "md5_v1",
            ),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_wash", "tok_w0")
        .await
        .unwrap();

    let strm_path = h.strm_dir.join("Avatar.strm");
    let mediainfo_cache = h.strm_dir.join("Avatar-mediainfo.json");
    let bif_cache = h.strm_dir.join("Avatar-320-10.bif");
    let trickplay_cache = h.strm_dir.join("Avatar.trickplay");
    let nfo_meta = h.strm_dir.join("Avatar.nfo");
    let expected_url = "http://127.0.0.1:5244/d/MediaDrive/Movies/Avatar.mkv";

    std::fs::write(&strm_path, expected_url).unwrap();
    std::fs::write(&mediainfo_cache, "{}").unwrap();
    std::fs::write(&bif_cache, "bifdata").unwrap();
    std::fs::write(&trickplay_cache, "trickdata").unwrap();
    std::fs::write(&nfo_meta, "<movie/>").unwrap();

    // Push in-place replacement with changed size and MD5.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_w1",
        "changes": [
            {
                "fileId": "vid_wash",
                "removed": false,
                "file": {
                    "id": "vid_wash",
                    "name": "Avatar.mkv",
                    "parents": ["fld_movies"],
                    "mimeType": "video/x-matroska",
                    "size": "4096",
                    "md5Checksum": "md5_v2",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": false
                }
            }
        ]
    })));

    let reports = h
        .coord
        .run_drive_incremental_sync("drv_wash", "TestWashUpgrade", false)
        .await
        .expect("wash_upgrade incremental sync should succeed");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].wash_upgrades_refreshed, 1);

    // Existing STRM preserved with intact content; paired stream caches purged; NFO preserved.
    assert_eq!(std::fs::read_to_string(&strm_path).unwrap(), expected_url);
    assert!(
        !mediainfo_cache.exists(),
        "Avatar-mediainfo.json must be removed"
    );
    assert!(!bif_cache.exists(), "Avatar-320-10.bif must be removed");
    assert!(
        !trickplay_cache.exists(),
        "Avatar.trickplay must be removed"
    );
    assert!(nfo_meta.exists(), "non-cache Avatar.nfo must remain intact");

    // Verify outbound webhook received a wash_upgrade DownstreamChangeEvent.
    let webhook_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/webhook/outbound")
        .collect();
    assert_eq!(webhook_reqs.len(), 1, "outbound webhook must be dispatched");
    let body = webhook_reqs[0]
        .body
        .as_ref()
        .expect("webhook body must be JSON");
    let changes = body["changes"]
        .as_array()
        .expect("native webhook payload must contain changes array");
    assert!(
        changes
            .iter()
            .any(|ev| ev["action"] == "wash_upgrade" && ev["media_kind"] == "strm"),
        "expected wash_upgrade event in webhook payload, got: {}",
        body
    );
}

// Mount-drop probes (local sign_file and remote sign_file_url) across
// incremental sync, full sync, and tree-pull window commits.

#[tokio::test]
async fn test_mount_drop_probes_local_and_remote_across_incremental_full_and_tree_pull() {
    let mount_dir = TempDir::new().expect("create mount_dir outside data_dir");
    let mut h = TestHarness::new().await;
    h.allow_local_root(mount_dir.path().to_path_buf());
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_mnt", "acc1", "tok_m0").await;
    let mut task = h
        .seed_task("task_mnt", "drv_mnt", "/MediaDrive/Movies")
        .await;

    let sign_file = mount_dir.path().join("mount_ready.flag");
    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks = vec![
        CloudStatusRule {
            id: "mc_local".to_string(),
            name: "LocalMountCheck".to_string(),
            enabled: true,
            sign_file: sign_file.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        },
        CloudStatusRule {
            id: "mc_remote".to_string(),
            name: "RemoteMountCheck".to_string(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: h.mock.sign_probe_url(),
        },
    ];
    h.db.save_config(&cfg).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_movies", "drv_mnt", "drv_mnt", "Movies"),
            make_video_node("vid_base", "drv_mnt", "fld_movies", "Base.mkv", 1024, "m0"),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_mnt", "tok_m0")
        .await
        .unwrap();

    // --- Part A: Local sign_file probe ---
    task.mount_check_group_id = "mc_local".to_string();
    h.db.upsert_task(&task).await.unwrap();

    // A1: Missing local sign_file blocks incremental sync & preserves start_page_token.
    let inc_blocked = h
        .coord
        .run_drive_incremental_sync("drv_mnt", "TestMountLocalInc", false)
        .await
        .expect("mount-blocked incremental returns error report");
    assert_eq!(inc_blocked.len(), 1);
    assert!(!inc_blocked[0].errors.is_empty());
    assert_eq!(h.mock.count_requests("/drive/v3/changes"), 0);
    assert_eq!(
        h.db.get_drive("drv_mnt")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_m0"
    );

    // A2: Missing local sign_file blocks full sync.
    let fs_blocked = h
        .coord
        .run_task_full_sync("task_mnt", SyncTriggerMode::FullTree, false, false)
        .await;
    assert!(
        fs_blocked.is_err(),
        "full sync must fail when local sign_file is missing"
    );
    assert!(!h.strm_dir.join("Base.strm").exists());

    // A3: Missing local sign_file blocks tree-pull window commit and preserves start_page_token.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_m1"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_movies", "drv_mnt", "Movies"),
            drive_video_json("vid_base", "fld_movies", "Base.mkv", 1024)
        ]
    })));
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_m2_window",
        "changes": [
            {
                "fileId": "vid_win_local",
                "removed": false,
                "file": drive_video_json("vid_win_local", "fld_movies", "WinLocal.mkv", 2048)
            }
        ]
    })));
    let drv_after_local_tp = h
        .coord
        .pull_drive_full_tree("drv_mnt")
        .await
        .expect("tree pull itself succeeds while deferring window commit");
    assert_eq!(
        drv_after_local_tp.start_page_token, "tok_m1",
        "tree-pull must NOT advance token to tok_m2_window when mount check fails"
    );
    assert!(
        !h.strm_dir.join("WinLocal.strm").exists(),
        "window video STRM must not be created when mount check fails"
    );

    // A4: Creating local sign_file unblocks incremental sync and advances start_page_token.
    std::fs::write(&sign_file, "ok").unwrap();
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_m2_ok",
        "changes": [
            {
                "fileId": "vid_local_ok",
                "removed": false,
                "file": drive_video_json("vid_local_ok", "fld_movies", "LocalOk.mkv", 2048)
            }
        ]
    })));
    let inc_ok = h
        .coord
        .run_drive_incremental_sync("drv_mnt", "TestMountLocalOk", false)
        .await
        .expect("healthy local sign_file must allow incremental sync");
    assert!(inc_ok[0].errors.is_empty());
    assert!(h.strm_dir.join("LocalOk.strm").exists());
    assert_eq!(
        h.db.get_drive("drv_mnt")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_m2_ok"
    );

    // --- Part B: Remote sign_file_url probe ---
    task.mount_check_group_id = "mc_remote".to_string();
    h.db.upsert_task(&task).await.unwrap();

    // B1: HTTP 500 blocks incremental sync, full sync, and tree-pull window commit.
    h.mock
        .set_sign_probe_status(StatusCode::INTERNAL_SERVER_ERROR);
    let inc_500 = h
        .coord
        .run_drive_incremental_sync("drv_mnt", "TestMountRemote500", false)
        .await
        .expect("HTTP 500 mount probe returns error report");
    assert!(!inc_500[0].errors.is_empty());
    assert_eq!(
        h.db.get_drive("drv_mnt")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_m2_ok"
    );

    let fs_500 = h
        .coord
        .run_task_full_sync("task_mnt", SyncTriggerMode::FullTree, false, false)
        .await;
    assert!(fs_500.is_err(), "HTTP 500 mount probe must block full sync");

    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_m3"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_movies", "drv_mnt", "Movies"),
            drive_video_json("vid_base", "fld_movies", "Base.mkv", 1024)
        ]
    })));
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_m4_window",
        "changes": [
            {
                "fileId": "vid_win_rem",
                "removed": false,
                "file": drive_video_json("vid_win_rem", "fld_movies", "WinRemote.mkv", 2048)
            }
        ]
    })));
    let drv_after_rem_tp = h
        .coord
        .pull_drive_full_tree("drv_mnt")
        .await
        .expect("tree pull with HTTP 500 mount probe should defer window commit");
    assert_eq!(
        drv_after_rem_tp.start_page_token, "tok_m3",
        "tree-pull must preserve tok_m3 when remote probe returns HTTP 500"
    );
    assert!(!h.strm_dir.join("WinRemote.strm").exists());

    // B2: HTTP 302 passes remote sign_file_url probe.
    h.mock.set_sign_probe_status(StatusCode::FOUND);
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_m4_302",
        "changes": [
            {
                "fileId": "vid_302",
                "removed": false,
                "file": drive_video_json("vid_302", "fld_movies", "RedirectOk.mkv", 2048)
            }
        ]
    })));
    let inc_302 = h
        .coord
        .run_drive_incremental_sync("drv_mnt", "TestMountRemote302", false)
        .await
        .expect("HTTP 302 must pass remote mount probe");
    assert!(inc_302[0].errors.is_empty());
    assert!(h.strm_dir.join("RedirectOk.strm").exists());
    assert_eq!(
        h.db.get_drive("drv_mnt")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_m4_302"
    );

    // B3: HTTP 200 passes remote sign_file_url probe on full sync.
    h.mock.set_sign_probe_status(StatusCode::OK);
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_m4_302",
        "changes": []
    })));
    let fs_200 = h
        .coord
        .run_task_full_sync("task_mnt", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("HTTP 200 must pass remote mount probe on full sync");
    assert!(fs_200.errors.is_empty());
    assert!(h.strm_dir.join("Base.strm").exists());
}

// MAX_CAS_ATTEMPTS exhaustion preserves newer concurrent cursor.

#[tokio::test]
async fn test_incremental_sync_cas_exhaustion_returns_empty_and_preserves_newer_cursor() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_cas", "acc1", "tok_0").await;
    h.seed_task("task_cas", "drv_cas", "/MediaDrive/Movies")
        .await;

    h.db.replace_drive_tree(
        &drv,
        &[make_folder_node(
            "fld_movies",
            "drv_cas",
            "drv_cas",
            "Movies",
        )],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_cas", "tok_0")
        .await
        .unwrap();

    // Register deterministic Notify gates on all 3 CAS attempts.
    let (arr1, pro1) = h.mock.add_changes_gate(1);
    let (arr2, pro2) = h.mock.add_changes_gate(2);
    let (arr3, pro3) = h.mock.add_changes_gate(3);

    for i in 1..=3 {
        h.mock.push_changes(MockResponse::ok(json!({
            "newStartPageToken": format!("tok_stale_{}", i),
            "changes": [
                {
                    "fileId": format!("vid_cas_{}", i),
                    "removed": false,
                    "file": drive_video_json(
                        &format!("vid_cas_{}", i),
                        "fld_movies",
                        &format!("Cas{}.mkv", i),
                        1024
                    )
                }
            ]
        })));
    }

    let coord = h.coord.clone();
    let sync_handle = tokio::spawn(async move {
        coord
            .run_drive_incremental_sync("drv_cas", "TestCasExhaust", false)
            .await
    });

    // Advance the DB start_page_token mid-flight during each of the 3 attempts.
    for (idx, (arr, pro)) in [(arr1, pro1), (arr2, pro2), (arr3, pro3)]
        .into_iter()
        .enumerate()
    {
        tokio::time::timeout(Duration::from_secs(5), arr.notified())
            .await
            .unwrap_or_else(|_| panic!("attempt {} should reach /drive/v3/changes", idx + 1));
        h.db.refresh_drive_stats_and_token("drv_cas", &format!("tok_race_{}", idx + 1))
            .await
            .unwrap();
        pro.notify_one();
    }

    let reports = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("CAS exhaustion should finish promptly")
        .expect("join handle should not panic")
        .expect("CAS exhaustion should return Ok(Vec::new())");
    assert!(
        reports.is_empty(),
        "3 consecutive CAS conflicts must return Ok(Vec::new()), got {:?}",
        reports
    );
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes"),
        3,
        "must attempt exactly MAX_CAS_ATTEMPTS (3) times"
    );
    assert_eq!(
        h.db.get_drive("drv_cas")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_race_3",
        "newer concurrent cursor tok_race_3 must not be overwritten"
    );
}

// Partial INCREMENTAL_BACKLOG_OVERFLOW task failure recovery.

#[tokio::test]
async fn test_incremental_backlog_overflow_partial_task_failure_reconciles_healthy_task() {
    let mount_dir = TempDir::new().expect("create mount_dir outside data_dir");
    let mut h = TestHarness::new().await;
    h.allow_local_root(mount_dir.path().to_path_buf());
    h.seed_account("acc1").await;
    let drv = h.seed_drive("drv_ovf_part", "acc1", "tok_ovf_0").await;

    let strm_bad = h.temp_dir.path().join("strm_bad");
    let strm_good = h.temp_dir.path().join("strm_good");
    std::fs::create_dir_all(&strm_bad).unwrap();
    std::fs::create_dir_all(&strm_good).unwrap();

    // Sign file exists during pre-flight check, then disappears during tree rebuild
    // so only `task_bad` fails post-overflow reconciliation while `task_good` succeeds.
    let bad_sign_file = mount_dir.path().join("bad_task_mount.flag");
    std::fs::write(&bad_sign_file, "ok").unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mc_bad_ovf".to_string(),
        name: "BadTaskMount".to_string(),
        enabled: true,
        sign_file: bad_sign_file.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    let mut task_bad = h
        .seed_task("task_bad", "drv_ovf_part", "/MediaDrive/Bad")
        .await;
    task_bad.strm_output_dir = strm_bad.to_string_lossy().to_string();
    task_bad.mount_check_group_id = "mc_bad_ovf".to_string();
    h.db.upsert_task(&task_bad).await.unwrap();

    let mut task_good = h
        .seed_task("task_good", "drv_ovf_part", "/MediaDrive/Good")
        .await;
    task_good.strm_output_dir = strm_good.to_string_lossy().to_string();
    h.db.upsert_task(&task_good).await.unwrap();

    h.db.replace_drive_tree(&drv, &[]).await.unwrap();
    h.db.refresh_drive_stats_and_token("drv_ovf_part", "tok_ovf_0")
        .await
        .unwrap();

    // 21 pages of changes trigger INCREMENTAL_BACKLOG_OVERFLOW (cap is 20).
    for p in 1..=21 {
        h.mock.push_changes(MockResponse::ok(json!({
            "nextPageToken": format!("pg_{}", p + 1),
            "changes": []
        })));
    }
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_ovf_rebuilt"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_bad", "drv_ovf_part", "Bad"),
            drive_video_json("vid_bad", "fld_bad", "BadVid.mkv", 2048),
            drive_folder_json("fld_good", "drv_ovf_part", "Good"),
            drive_video_json("vid_good", "fld_good", "GoodVid.mkv", 4096)
        ]
    })));
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_ovf_rebuilt",
        "changes": []
    })));

    // Gate `/drive/v3/files` so we drop `bad_sign_file` deterministically before reconciliation.
    let (files_arrived, files_proceed) = h.mock.set_files_gate(1);

    let coord = h.coord.clone();
    let sync_handle = tokio::spawn(async move {
        coord
            .run_drive_incremental_sync("drv_ovf_part", "TestOverflowPartial", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), files_arrived.notified())
        .await
        .expect("overflow rebuild should reach /drive/v3/files");
    std::fs::remove_file(&bad_sign_file).unwrap();
    files_proceed.notify_one();

    let reconciled = tokio::time::timeout(Duration::from_secs(10), sync_handle)
        .await
        .expect("overflow recovery should finish promptly")
        .expect("join handle should not panic")
        .expect("partial task failure during overflow reconciliation must not abort healthy tasks");

    assert_eq!(
        reconciled.len(),
        1,
        "only the healthy task should return reconciled stats"
    );
    assert_eq!(reconciled[0].task_id, "task_good");
    assert_eq!(reconciled[0].strm_created, 1);
    assert!(
        strm_good.join("GoodVid.strm").exists(),
        "healthy task_good must still be reconciled"
    );
    assert!(
        !strm_bad.join("BadVid.strm").exists(),
        "failed task_bad must remain blocked"
    );
    assert_eq!(
        h.db.get_drive("drv_ovf_part")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_ovf_rebuilt"
    );
}

// Watch-channel DB write failure rollback via compensating stop_watch_channel.

#[tokio::test]
async fn test_watch_channel_renewal_db_failure_stops_new_channel_and_preserves_old() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let mut drv = h.seed_drive("drv_wf", "acc1", "tok_wf0").await;
    drv.watch_channel_id = "ch_old_persist".to_string();
    drv.watch_resource_id = "res_old_persist".to_string();
    drv.watch_expiration = Some((Utc::now().timestamp() + 3600) * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    // Install a temporary SQLite BEFORE UPDATE trigger on gd_drives to fail update_drive_watch_channel.
    {
        let conn = rusqlite::Connection::open(&h.db_path).expect("open test sqlite db");
        conn.execute_batch(
            "CREATE TRIGGER test_fail_watch_update
             BEFORE UPDATE ON gd_drives
             BEGIN
                 SELECT RAISE(ABORT, 'simulated_watch_db_write_failure');
             END;",
        )
        .expect("create temporary trigger");
    }

    let renewed_exp = (Utc::now().timestamp() + 6 * 86400) * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_new_leaked",
        "expiration": renewed_exp.to_string()
    })));

    let renewed = renew_drive_watch_channel(
        &h.coord,
        "drv_wf",
        "https://public.example.com",
        "/gd-webhook",
        "watch_secret",
    )
    .await;
    assert!(
        !renewed,
        "renew_drive_watch_channel must return false when DB update fails"
    );

    // Inspect recorded watch & stop calls.
    let reqs = h.mock.recorded_requests();
    let watch_req = reqs
        .iter()
        .find(|r| r.path == "/drive/v3/changes/watch")
        .expect("POST /drive/v3/changes/watch must be called");
    let new_channel_id = watch_req
        .body
        .as_ref()
        .and_then(|b| b["id"].as_str())
        .expect("watch request must include generated channel id")
        .to_string();
    assert_ne!(new_channel_id, "ch_old_persist");

    let stop_reqs: Vec<_> = reqs
        .iter()
        .filter(|r| r.path == "/drive/v3/channels/stop")
        .collect();
    assert_eq!(
        stop_reqs.len(),
        1,
        "compensating POST /drive/v3/channels/stop must be called exactly once"
    );
    let stop_body = stop_reqs[0]
        .body
        .as_ref()
        .expect("stop request must have JSON body");
    assert_eq!(
        stop_body["id"].as_str(),
        Some(new_channel_id.as_str()),
        "compensating stop must target the newly registered channel id"
    );
    assert_eq!(
        stop_body["resourceId"].as_str(),
        Some("res_new_leaked"),
        "compensating stop must target the newly registered resource id"
    );

    // Previously persisted watch channel must remain untouched in SQLite.
    let after_fail = h.db.get_drive("drv_wf").await.unwrap().unwrap();
    assert_eq!(after_fail.watch_channel_id, "ch_old_persist");
    assert_eq!(after_fail.watch_resource_id, "res_old_persist");

    // Drop the temporary trigger and verify subsequent renewal succeeds normally.
    {
        let conn = rusqlite::Connection::open(&h.db_path).expect("open test sqlite db");
        conn.execute_batch("DROP TRIGGER test_fail_watch_update;")
            .expect("drop temporary trigger");
    }
    h.mock.clear_requests();
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_new_ok",
        "expiration": renewed_exp.to_string()
    })));
    let renewed_ok = renew_drive_watch_channel(
        &h.coord,
        "drv_wf",
        "https://public.example.com",
        "/gd-webhook",
        "watch_secret",
    )
    .await;
    assert!(
        renewed_ok,
        "renewal should succeed once DB trigger is removed"
    );
    let after_ok = h.db.get_drive("drv_wf").await.unwrap().unwrap();
    assert_ne!(after_ok.watch_channel_id, "ch_old_persist");
    assert_eq!(after_ok.watch_resource_id, "res_new_ok");
}

#[tokio::test]
async fn test_missing_resource_errors_and_circuit_breaker_below_threshold_boundary() {
    let h = TestHarness::new().await;

    // Missing drive and missing task IDs must return explicit errors without side effects.
    let missing_inc = h
        .coord
        .run_drive_incremental_sync("drv_does_not_exist", "Manual", false)
        .await;
    assert!(
        missing_inc.is_err(),
        "incremental sync for nonexistent drive must fail"
    );

    let missing_full = h
        .coord
        .run_task_full_sync(
            "task_does_not_exist",
            SyncTriggerMode::FullTree,
            false,
            false,
        )
        .await;
    assert!(
        missing_full.is_err(),
        "full sync for nonexistent task must fail"
    );

    // When deletions stay strictly below both max_delete_count and max_delete_ratio,
    // full sync must proceed without tripping the circuit breaker.
    h.seed_account("acc_ok").await;
    let drv = h.seed_drive("drv_cb_ok", "acc_ok", "tok_ok0").await;
    let mut task = h
        .seed_task("task_cb_ok", "drv_cb_ok", "/MediaDrive/Movies")
        .await;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 3;
    task.max_delete_ratio = 0.50;
    h.db.upsert_task(&task).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_folder_node("fld_m", "drv_cb_ok", "drv_cb_ok", "Movies"),
            make_video_node("v1", "drv_cb_ok", "fld_m", "Keep1.mkv", 1024, "m1"),
            make_video_node("v2", "drv_cb_ok", "fld_m", "Keep2.mkv", 1024, "m2"),
            make_video_node("v3", "drv_cb_ok", "fld_m", "Keep3.mkv", 1024, "m3"),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_cb_ok", "tok_ok0")
        .await
        .unwrap();

    for keep in ["Keep1", "Keep2", "Keep3"] {
        std::fs::write(
            h.strm_dir.join(format!("{}.strm", keep)),
            format!("http://127.0.0.1:5244/d/MediaDrive/Movies/{}.mkv", keep),
        )
        .unwrap();
    }
    let stale = h.strm_dir.join("SingleStale.strm");
    std::fs::write(
        &stale,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/SingleStale.mkv",
    )
    .unwrap();

    let stats = h
        .coord
        .run_task_full_sync("task_cb_ok", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("below-threshold full sync should succeed");
    assert!(!stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 1);
    assert!(
        !stale.exists(),
        "below-threshold stale STRM must be deleted directly"
    );
    assert!(
        h.strm_dir.join("Keep1.strm").exists(),
        "live STRM must remain intact"
    );
    assert!(
        h.db.list_pending_approvals().await.unwrap().is_empty(),
        "no circuit breaker approval batch should be created below threshold"
    );
}
