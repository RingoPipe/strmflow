use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::Arc;

#[tokio::test]
async fn test_circuit_breaker_ignores_unchanged_invalid_and_duplicate_create_candidates() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("cb_prevalidate.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    for i in 1..=5 {
        std::fs::write(
            show_dir.join(format!("Del{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Del{:02}.mkv", i),
        )
        .unwrap();
    }
    for i in 1..=2 {
        std::fs::write(
            show_dir.join(format!("Existing{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Existing{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_pv", "proj-pv", true);
    let drive = make_cb_test_drive("drv_pv", &acc.id, "MediaDrive");
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_pv".into();
    task.cloud_monitor_path = "/MediaDrive".into();
    task.strm_mode = StrmMode::Local;
    task.local_mount_root = "/mnt".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 3;
    task.max_delete_ratio = 0.99;

    let mk_add = |id: &str, path: &str, name: &str| ResolvedCloudChange {
        file_id: id.into(),
        is_dir: false,
        old_path: None,
        new_path: Some(path.into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: id.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "md5".into(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };

    let mut batch: Vec<ResolvedCloudChange> = (1..=5)
        .map(|i| ResolvedCloudChange {
            file_id: format!("del_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Del{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Del{:02}.mkv", i),
            old_parent_id: "p_show".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();
    // Two unchanged existing targets, two invalid path-traversal targets, and two duplicates of one new target
    batch.push(mk_add(
        "ex_1",
        "/MediaDrive/ShowA/Existing01.mkv",
        "Existing01.mkv",
    ));
    batch.push(mk_add(
        "ex_2",
        "/MediaDrive/ShowA/Existing02.mkv",
        "Existing02.mkv",
    ));
    batch.push(mk_add("bad_1", "/MediaDrive/../escape1.mkv", "escape1.mkv"));
    batch.push(mk_add("bad_2", "/MediaDrive/../escape2.mkv", "escape2.mkv"));
    batch.push(mk_add(
        "dup_1",
        "/MediaDrive/ShowA/NewUnique.mkv",
        "NewUnique.mkv",
    ));
    batch.push(mk_add(
        "dup_2",
        "/MediaDrive/ShowA/NewUnique.mkv",
        "NewUnique.mkv",
    ));

    let overlay = StagedTreeOverlay::default();
    let (blocked_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(
        blocked_stats.circuit_breaker_triggered,
        "5 deletes minus 1 verified new create (= 4) must exceed max_delete_count 3"
    );
    assert_eq!(blocked_stats.strm_deleted, 0);
    assert_eq!(blocked_stats.strm_created, 1);
    assert!(show_dir.join("Del01.strm").exists());
    assert!(show_dir.join("NewUnique.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 0);

    // Raise threshold so deletes proceed; actual_net_deletes must subtract only stats.strm_created
    task.max_delete_count = 10;
    let (applied_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!applied_stats.circuit_breaker_triggered);
    assert_eq!(applied_stats.strm_deleted, 5);
    assert_eq!(applied_stats.strm_created, 0);
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        5,
        "unchanged, invalid, and duplicate candidates must not reduce actual_net_deletes"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_circuit_breaker_delete_ledger_persists_across_coordinator_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("cb_restart.db");
    let db1 = Database::open(&db_path).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db1.save_config(&cfg).await.unwrap();
    let coord1 = SyncCoordinator::new(
        db1,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    for i in 1..=20 {
        std::fs::write(
            show_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_rst", "proj-rst", true);
    let drive = make_cb_test_drive("drv_rst", &acc.id, "MediaDrive");
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_rst".into();
    task.cloud_monitor_path = "/MediaDrive".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 15;
    task.max_delete_ratio = 0.99;

    let mk_del = |i: usize| ResolvedCloudChange {
        file_id: format!("ep_{}", i),
        is_dir: false,
        old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
        new_path: None,
        old_name: format!("Ep{:02}.mkv", i),
        old_parent_id: "p_show".into(),
        old_md5: String::new(),
        old_size: 0,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let overlay = StagedTreeOverlay::default();
    let batch1: Vec<ResolvedCloudChange> = (1..=10).map(mk_del).collect();
    let (stats1, _) = coord1
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &batch1,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!stats1.circuit_breaker_triggered);
    assert_eq!(stats1.strm_deleted, 10);
    coord1.shutdown_log_writer().await;

    // Simulate process restart with a fresh Database handle and SyncCoordinator
    let db2 = Database::open(&db_path).unwrap();
    let coord2 = SyncCoordinator::new(
        db2,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let batch2: Vec<ResolvedCloudChange> = (11..=16).map(mk_del).collect();
    let (stats2, _) = coord2
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &batch2,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(
        stats2.circuit_breaker_triggered,
        "persisted 10 deletes + 6 new deletes (= 16) must trigger breaker after restart"
    );
    assert_eq!(stats2.strm_deleted, 0);
    assert!(show_dir.join("Ep11.strm").exists());
    assert!(show_dir.join("Ep16.strm").exists());
    assert_eq!(coord2.recent_task_delete_count(&task.id).await.unwrap(), 10);

    coord2.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cas_mismatch_retries_without_deleting_local_strms_or_recording_ledger() {
    use axum::{
        extract::{Query, State},
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone)]
    struct CasState {
        db: Database,
        drive_id: String,
        target_strm: PathBuf,
        changes_hits: Arc<AtomicUsize>,
        strm_existed_on_retry: Arc<AtomicBool>,
        ledger_on_retry: Arc<AtomicUsize>,
    }

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cas_retry.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let target_strm = show_dir.join("Ep01.strm");
    std::fs::write(&target_strm, "/mnt/CasDrive/ShowA/Ep01.mkv").unwrap();

    let state = CasState {
        db: db.clone(),
        drive_id: "drv_cas_del".into(),
        target_strm: target_strm.clone(),
        changes_hits: Arc::new(AtomicUsize::new(0)),
        strm_existed_on_retry: Arc::new(AtomicBool::new(false)),
        ledger_on_retry: Arc::new(AtomicUsize::new(usize::MAX)),
    };

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cas", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(
                |State(st): State<CasState>,
                 Query(params): Query<std::collections::HashMap<String, String>>| async move {
                    let hit = st.changes_hits.fetch_add(1, Ordering::SeqCst);
                    if hit == 0 {
                        assert_eq!(params.get("pageToken").map(String::as_str), Some("tok_1"));
                        Json(json!({
                            "newStartPageToken": "tok_2",
                            "changes": [
                                { "fileId": "f_ep01", "removed": true },
                                {
                                    "fileId": "f_meta_hook",
                                    "removed": false,
                                    "file": {
                                        "id": "f_meta_hook",
                                        "name": "hook.nfo",
                                        "mimeType": "text/xml",
                                        "parents": ["dir_show"],
                                        "size": "8",
                                        "md5Checksum": "md5_hook",
                                        "modifiedTime": "2026-01-02T00:00:00Z",
                                        "trashed": false
                                    }
                                }
                            ]
                        }))
                    } else {
                        assert_eq!(
                            params.get("pageToken").map(String::as_str),
                            Some("tok_concurrent")
                        );
                        st.strm_existed_on_retry
                            .store(st.target_strm.exists(), Ordering::SeqCst);
                        let ledger = st
                            .db
                            .sum_recent_task_deletes_at(
                                "task_cas_del",
                                Utc::now().timestamp(),
                                15 * 60,
                            )
                            .await
                            .unwrap();
                        st.ledger_on_retry.store(ledger, Ordering::SeqCst);
                        Json(json!({
                            "newStartPageToken": "tok_concurrent",
                            "changes": []
                        }))
                    }
                },
            ),
        )
        .route(
            "/drive/v3/files/f_meta_hook",
            get(|State(st): State<CasState>| async move {
                // Simulate a concurrent cursor advance right before CAS commit
                let mut drv = st.db.get_drive(&st.drive_id).await.unwrap().unwrap();
                drv.start_page_token = "tok_concurrent".into();
                st.db.upsert_drive(&drv).await.unwrap();
                "<hook/>"
            }),
        )
        .with_state(state.clone());

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cas_del", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_cb_test_drive("drv_cas_del", &acc.id, "CasDrive");
    drive.start_page_token = "tok_1".into();
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_show".into(),
                drive_id: "drv_cas_del".into(),
                parent_id: "drv_cas_del".into(),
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
                id: "f_ep01".into(),
                drive_id: "drv_cas_del".into(),
                parent_id: "dir_show".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_ep01".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_cas_del", &strm_dir, &mount_dir);
    task.id = "task_cas_del".into();
    task.cloud_monitor_path = "/CasDrive".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let reports = coord
        .run_drive_incremental_sync("drv_cas_del", "ManualIncremental", false)
        .await
        .unwrap();
    assert!(reports.is_empty());
    assert_eq!(state.changes_hits.load(Ordering::SeqCst), 2);
    assert!(
        state.strm_existed_on_retry.load(Ordering::SeqCst),
        "CAS mismatch retry must not delete local STRM files before commit succeeds"
    );
    assert_eq!(
        state.ledger_on_retry.load(Ordering::SeqCst),
        0,
        "CAS mismatch retry must not write to task_delete_events before commit succeeds"
    );
    assert!(target_strm.exists());
    assert!(
        !show_dir.join("hook.nfo").exists(),
        "CAS mismatch retry must not move staged metadata into final target path before commit"
    );
    assert_eq!(
        coord
            .recent_task_delete_count("task_cas_del")
            .await
            .unwrap(),
        0
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_circuit_breaker_batch_extension_wash_same_path_strm_zero_net_deletes() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("cb_batch_wash.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let mut changes = Vec::with_capacity(20);
    for i in 1..=20 {
        let ep = format!("Ep{:02}", i);
        std::fs::write(
            show_dir.join(format!("{}.strm", ep)),
            format!("/mnt/WashDrive/ShowA/{}.mp4", ep),
        )
        .unwrap();
        changes.push(ResolvedCloudChange {
            file_id: format!("f_ep_{:02}", i),
            is_dir: false,
            old_path: Some(format!("/WashDrive/ShowA/{}.mp4", ep)),
            new_path: Some(format!("/WashDrive/ShowA/{}.mkv", ep)),
            old_parent_id: "dir_show".into(),
            old_name: format!("{}.mp4", ep),
            old_md5: format!("md5_mp4_{:02}", i),
            old_size: 1024 * 1024 * 40,
            new_node: Some(CloudNode {
                id: format!("f_ep_{:02}", i),
                drive_id: "drv_wash".into(),
                parent_id: "dir_show".into(),
                name: format!("{}.mkv", ep),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 60,
                md5_checksum: format!("md5_mkv_{:02}", i),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        });
    }

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = make_test_sa_account("acc_wash", "proj-wash", true);
    let drive = make_cb_test_drive("drv_wash", &acc.id, "WashDrive");
    let mut task = make_test_meta_task("drv_wash", &strm_dir, &mount_dir);
    task.id = "task_wash".into();
    task.cloud_monitor_path = "/WashDrive".into();
    task.strm_exts = ".mp4,.mkv".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 5;
    task.max_delete_ratio = 0.2;
    task.enable_paired_orphan_gc = false;

    let overlay = StagedTreeOverlay::default();
    let cfg = AppConfig::default();
    let (stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();

    assert!(
        !stats.circuit_breaker_triggered,
        "batch extension wash of 20 same-path STRMs must have 0 net deletes and not trip circuit breaker"
    );
    assert_eq!(stats.strm_deleted, 20);
    assert_eq!(stats.strm_created, 20);
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        0,
        "zero net deletes must record 0 in delete ledger"
    );
    for i in 1..=20 {
        let ep_strm = show_dir.join(format!("Ep{:02}.strm", i));
        assert!(ep_strm.exists());
        assert!(std::fs::read_to_string(&ep_strm)
            .unwrap()
            .contains(&format!("Ep{:02}.mkv", i)));
    }

    coord.shutdown_log_writer().await;
}
