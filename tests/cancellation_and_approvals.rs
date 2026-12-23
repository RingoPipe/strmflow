mod common;

use chrono::Utc;
use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use serde_json::json;
use std::time::Duration;
use strmflow::models::{ApprovalBatchKind, CloudNode, PendingApprovalBatch, SyncTriggerMode};

#[tokio::test]
async fn test_mid_sync_cancellation_during_tree_pull_preserves_existing_state() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv_cancel = h.seed_drive("drv_cancel", "acc1", "tok_before").await;

    // Seed existing DB tree + existing STRM on disk before starting the full pull.
    h.db.replace_drive_tree(
        &drv_cancel,
        &[CloudNode {
            id: "vid_existing".to_string(),
            drive_id: "drv_cancel".to_string(),
            parent_id: "drv_cancel".to_string(),
            name: "Existing.mkv".to_string(),
            mime_type: "video/x-matroska".to_string(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5_ex".to_string(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_cancel", "tok_before")
        .await
        .unwrap();
    let existing_strm = h.strm_dir.join("Existing.strm");
    std::fs::write(
        &existing_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Existing.mkv",
    )
    .unwrap();

    // Page 1 returns a nextPageToken; page 2 parks on a gate so we can deterministically cancel.
    h.mock.push_start_page_token(MockResponse::ok(json!({
        "startPageToken": "tok_after_cancel"
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "nextPageToken": "page_2",
        "files": [drive_folder_json("fld_movies", "drv_cancel", "Movies")]
    })));
    h.mock.push_files(MockResponse::ok(json!({
        "files": [drive_video_json("vid_new", "fld_movies", "New.mkv", 2048)]
    })));
    let (arrived, proceed) = h.mock.set_files_gate(2);

    let coord = h.coord.clone();
    let pull_handle = tokio::spawn(async move { coord.pull_drive_full_tree("drv_cancel").await });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("page 2 request should arrive at mock server");

    let active = h.coord.list_active_jobs();
    assert!(
        !active.is_empty(),
        "tree pull job must be registered in active jobs"
    );
    h.coord
        .cancel_job(&active[0].id)
        .expect("cancel_job should succeed");
    proceed.notify_one();

    let returned_drv = tokio::time::timeout(Duration::from_secs(5), pull_handle)
        .await
        .expect("pull_drive_full_tree should terminate promptly after cancellation")
        .expect("join handle should not panic")
        .expect("cancelled pull_drive_full_tree returns unchanged prior DriveRecord");
    assert_eq!(
        returned_drv.start_page_token, "tok_before",
        "returned DriveRecord must preserve prior start_page_token on cancellation"
    );

    // Existing token, DB nodes, and STRM files must be completely untouched.
    let drv = h.db.get_drive("drv_cancel").await.unwrap().unwrap();
    assert_eq!(drv.start_page_token, "tok_before");
    let nodes = h.db.list_all_drive_nodes("drv_cancel").await.unwrap();
    assert!(
        nodes.iter().any(|n| n.id == "vid_existing"),
        "existing node must be preserved"
    );
    assert!(
        !nodes
            .iter()
            .any(|n| n.id == "fld_movies" || n.id == "vid_new"),
        "cancelled pull must not commit partial or new nodes"
    );
    assert!(existing_strm.exists(), "Existing.strm must remain intact");
}

#[tokio::test]
async fn test_mid_sync_cancellation_skips_orphan_cleanup_and_preserves_existing_strms() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv_orph = h.seed_drive("drv_orph", "acc1", "tok_1").await;
    h.seed_task("task_orph", "drv_orph", "/MediaDrive/Movies")
        .await;

    h.db.replace_drive_tree(
        &drv_orph,
        &[
            CloudNode {
                id: "fld_movies".to_string(),
                drive_id: "drv_orph".to_string(),
                parent_id: "drv_orph".to_string(),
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
                id: "vid_keep".to_string(),
                drive_id: "drv_orph".to_string(),
                parent_id: "fld_movies".to_string(),
                name: "KeepMe.mkv".to_string(),
                mime_type: "video/x-matroska".to_string(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5_keep".to_string(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_orph", "tok_1")
        .await
        .unwrap();

    // Place both an expected STRM and an un-indexed "orphan" STRM on disk.
    // Because the sync will be cancelled mid-flight, orphan cleanup MUST be skipped.
    let keep_strm = h.strm_dir.join("KeepMe.strm");
    let orphan_strm = h.strm_dir.join("UnscannedOrphan.strm");
    std::fs::write(
        &keep_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/KeepMe.mkv",
    )
    .unwrap();
    std::fs::write(
        &orphan_strm,
        "http://127.0.0.1:5244/d/MediaDrive/Movies/UnscannedOrphan.mkv",
    )
    .unwrap();

    // Park PreTreeSyncCatchup on GET /drive/v3/changes so we can cancel the task job cleanly.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_1",
        "changes": []
    })));
    let (arrived, proceed) = h.mock.set_changes_gate(1);

    let coord = h.coord.clone();
    let sync_handle = tokio::spawn(async move {
        coord
            .run_task_full_sync("task_orph", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("PreTreeSyncCatchup request should arrive");

    let active = h.coord.list_active_jobs();
    let task_job = active
        .iter()
        .find(|j| j.kind == "task_sync")
        .expect("task_sync job must be active");
    h.coord
        .cancel_job(&task_job.id)
        .expect("cancel task_sync job");
    proceed.notify_one();

    let result = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("cancelled task sync should finish promptly")
        .expect("join handle should not panic");

    match result {
        Err(err) => {
            assert!(
                err.to_string().contains("已取消"),
                "expected cooperative cancellation error, got: {}",
                err
            );
        }
        Ok(stats) => {
            assert_eq!(stats.strm_deleted, 0, "cancelled sync must delete 0 STRMs");
            assert!(
                stats
                    .sample_actions
                    .iter()
                    .any(|s| s.contains("已跳过孤儿清理阶段")),
                "sample_actions should record that orphan cleanup was skipped: {:?}",
                stats.sample_actions
            );
        }
    }
    assert!(keep_strm.exists(), "KeepMe.strm must be preserved");
    assert!(
        orphan_strm.exists(),
        "UnscannedOrphan.strm must be preserved when mid-sync cancellation skips orphan cleanup"
    );
}

#[tokio::test]
async fn test_approve_pending_batch_happy_path_and_partial_failure_retains_row() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let drv_app = h.seed_drive("drv_app", "acc1", "tok_1").await;
    h.db.replace_drive_tree(
        &drv_app,
        &[CloudNode {
            id: "fld_movies_app".to_string(),
            drive_id: "drv_app".to_string(),
            parent_id: "drv_app".to_string(),
            name: "Movies".to_string(),
            mime_type: "application/vnd.google-apps.folder".to_string(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_app", "tok_1")
        .await
        .unwrap();
    h.seed_task("task_app", "drv_app", "/MediaDrive/Movies")
        .await;

    // 1. Happy path: deletes both individual STRM and folder subtree, removes approval row.
    let movie_strm = h.strm_dir.join("MovieA.strm");
    let show_dir = h.strm_dir.join("ShowB");
    std::fs::create_dir_all(&show_dir).unwrap();
    let ep_strm = show_dir.join("E01.strm");
    std::fs::write(&movie_strm, "url_a").unwrap();
    std::fs::write(&ep_strm, "url_b").unwrap();

    let happy_batch = PendingApprovalBatch {
        id: "batch_happy".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_app".to_string(),
        task_name: "Task-task_app".to_string(),
        created_at: Utc::now(),
        reason: "circuit breaker test".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec![movie_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![show_dir.to_string_lossy().to_string()],
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    h.db.save_pending_approval(&happy_batch).await.unwrap();

    let stats = h
        .coord
        .approve_pending_batch("batch_happy")
        .await
        .expect("happy-path approval should succeed");
    assert_eq!(stats.mode, "delete_approved");
    assert_eq!(stats.strm_deleted, 2);
    assert!(!movie_strm.exists());
    assert!(!show_dir.exists());
    assert!(
        h.db.get_pending_approval("batch_happy")
            .await
            .unwrap()
            .is_none(),
        "approval row must be removed after successful deletion"
    );

    // 2. Partial-failure path: creating `locked_strm` as a directory causes `std::fs::remove_file`
    // to fail deterministically on Linux (root & non-root), macOS, and Windows -> returns Err AND
    // retains the pending approval row in SQLite so retrying after resolving the conflict works!
    let locked_dir = h.strm_dir.join("LockedDir");
    let locked_strm = locked_dir.join("Locked.strm");
    std::fs::create_dir_all(&locked_strm).unwrap();

    let removable_strm = h.strm_dir.join("Removable.strm");
    std::fs::write(&removable_strm, "url_rem").unwrap();

    let fail_batch = PendingApprovalBatch {
        id: "batch_partial_fail".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_app".to_string(),
        task_name: "Task-task_app".to_string(),
        created_at: Utc::now(),
        reason: "partial failure test".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec![
            removable_strm.to_string_lossy().to_string(),
            locked_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    h.db.save_pending_approval(&fail_batch).await.unwrap();

    let res = h.coord.approve_pending_batch("batch_partial_fail").await;
    assert!(
        res.is_err(),
        "approve_pending_batch must return Err when local delete fails"
    );
    assert!(
        !removable_strm.exists(),
        "Removable.strm should have been deleted before the failing path"
    );
    assert!(
        locked_strm.exists() && locked_strm.is_dir(),
        "blocking directory at Locked.strm should still exist on disk after failed delete"
    );
    assert!(
        h.db.get_pending_approval("batch_partial_fail")
            .await
            .unwrap()
            .is_some(),
        "pending approval row MUST be retained in SQLite when local delete fails"
    );

    // Replace the blocking directory with a regular file and retry — should now succeed and clear the row.
    std::fs::remove_dir(&locked_strm).unwrap();
    std::fs::write(&locked_strm, "url_locked").unwrap();
    let retry_stats = h
        .coord
        .approve_pending_batch("batch_partial_fail")
        .await
        .expect("retry after replacing blocking directory with file should succeed");
    assert_eq!(retry_stats.strm_deleted, 1);
    assert!(!locked_strm.exists());
    assert!(
        h.db.get_pending_approval("batch_partial_fail")
            .await
            .unwrap()
            .is_none(),
        "pending approval row should be removed once retry succeeds"
    );
}
