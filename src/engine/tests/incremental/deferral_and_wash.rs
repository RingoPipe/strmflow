use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_incremental_deferral_cap_force_advances_and_suppresses_retry_notification_history_storm(
) {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_cap_storm_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let webhook_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let alist_hits = Arc::new(AtomicUsize::new(0));
    let wh_c = webhook_hits.clone();
    let rc_c = rclone_hits.clone();
    let al_c = alist_hits.clone();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_cap",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_cap_2",
                    "changes": [
                        {
                            "fileId": "vid_ok",
                            "removed": false,
                            "file": {
                                "id": "vid_ok",
                                "name": "Movie.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_a"],
                                "size": "104857600",
                                "md5Checksum": "md5_vid",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_500",
                            "removed": false,
                            "file": {
                                "id": "meta_500",
                                "name": "broken.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_500",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "persistent transient-looking 500",
                )
            }),
        )
        .route(
            "/webhook",
            post(move || {
                let c = wh_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let c = rc_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": { "": "OK" } }))
                }
            }),
        )
        .route(
            "/api/fs/list",
            post(move || {
                let c = al_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "code": 200, "message": "success" }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 0;
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_1".into(),
        name: "TestWH".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        timeout_seconds: 5,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_1".into(),
        name: "TestRC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 5,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![PathRule {
            from_prefix: "/MediaDrive".into(),
            to_prefix: "MediaDrive".into(),
        }],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al_1".into(),
        name: "TestAL".into(),
        enabled: true,
        host: base_url.clone(),
        token: "tok".into(),
        timeout_seconds: 5,
        mappings: vec![],
        regex_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let acc = GoogleAccount {
        id: "acc_cap".into(),
        name: "AccCap".into(),
        email: "cap@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_cap";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_cap_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "show_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_cap".into();
    task.name = "TaskCap".into();
    task.download_missing_meta = true;
    task.force_overwrite_strm = true;
    db.upsert_task(&task).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Initial deferred attempt: records 1 history entry and dispatches downstream once.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_cap_1"
    );
    let hist_after_1 = db.list_history(50).await.unwrap().len();
    assert_eq!(hist_after_1, 1);
    let wh_after_1 = webhook_hits.load(Ordering::SeqCst);
    let rc_after_1 = rclone_hits.load(Ordering::SeqCst);
    let al_after_1 = alist_hits.load(Ordering::SeqCst);
    assert!(wh_after_1 >= 1, "initial attempt should notify webhook");
    assert!(rc_after_1 >= 1, "initial attempt should notify rclone");
    assert!(al_after_1 >= 1, "initial attempt should notify alist");

    // Consecutive deferred retries (attempts 2 and 3) must keep token deferred while
    // suppressing duplicate history rows and downstream/Rclone/Alist notifications.
    for attempt in 2..=crate::engine::MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let _ = coord
            .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
            .await
            .unwrap();
        assert_eq!(
            db.get_drive(drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_cap_1",
            "attempt {} should still defer before cap is exceeded",
            attempt
        );
        assert_eq!(
            db.list_history(50).await.unwrap().len(),
            hist_after_1,
            "attempt {} must suppress duplicate history rows",
            attempt
        );
        assert_eq!(
            webhook_hits.load(Ordering::SeqCst),
            wh_after_1,
            "attempt {} must suppress duplicate webhook calls",
            attempt
        );
        assert_eq!(
            rclone_hits.load(Ordering::SeqCst),
            rc_after_1,
            "attempt {} must suppress duplicate rclone refreshes",
            attempt
        );
        assert_eq!(
            alist_hits.load(Ordering::SeqCst),
            al_after_1,
            "attempt {} must suppress duplicate alist refreshes",
            attempt
        );
    }

    // Next attempt exceeds MAX_CONSECUTIVE_TOKEN_DEFERRALS: logs ERROR and force-advances.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_cap_2",
        "reaching consecutive deferral cap must force-advance start_page_token"
    );
    assert!(
        db.get_node("vid_ok").await.unwrap().is_some(),
        "force-commit on deferral cap must commit gd_nodes along with new_token"
    );
    assert_eq!(
        rclone_hits.load(Ordering::SeqCst),
        rc_after_1,
        "force-advance on deferral cap must not re-fire duplicate rclone refreshes"
    );
    assert_eq!(
        alist_hits.load(Ordering::SeqCst),
        al_after_1,
        "force-advance on deferral cap must not re-fire duplicate alist refreshes"
    );
    let has_cap_error_log = coord
        .log_ring
        .lock()
        .iter()
        .any(|ev| ev.level == "ERROR" && ev.message.contains("达到暂缓上限"));
    assert!(
        has_cap_error_log,
        "force-advance on deferral cap must emit an ERROR log"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_same_path_meta_and_folder_replace_survive_post_commit_deletes() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("same_path_meta_replace.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_a = strm_dir.join("ShowA");
    let show_b = strm_dir.join("ShowB");
    std::fs::create_dir_all(&show_a).unwrap();
    std::fs::create_dir_all(&show_b).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed old metadata files that will be deleted and replaced at the exact same paths.
    std::fs::write(show_a.join("poster.nfo"), "<old-poster/>").unwrap();
    std::fs::write(show_b.join("tvshow.nfo"), "<old-tvshow/>").unwrap();
    std::fs::write(show_b.join("Ep01.strm"), "/mnt/ReplaceDrive/ShowB/Ep01.mp4").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_rep", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/f_poster_new",
            get(|| async { "<new-poster/>" }),
        )
        .route(
            "/drive/v3/files/f_tvshow_new",
            get(|| async { "<new-tvshow/>" }),
        );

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

    let acc = make_test_sa_account_with_token_uri("acc_rep", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let drive = make_cb_test_drive("drv_rep", &acc.id, "ReplaceDrive");
    db.upsert_drive(&drive).await.unwrap();

    // KeepLocal would skip downloading if stale pre-delete disk state were inspected.
    let mut task = make_test_meta_task("drv_rep", &strm_dir, &mount_dir);
    task.id = "task_rep".into();
    task.cloud_monitor_path = "/ReplaceDrive".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let new_poster_node = CloudNode {
        id: "f_poster_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_a".into(),
        name: "poster.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 13,
        md5_checksum: "md5_poster_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let new_tvshow_node = CloudNode {
        id: "f_tvshow_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_b_new".into(),
        name: "tvshow.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 13,
        md5_checksum: "md5_tvshow_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let new_ep01_node = CloudNode {
        id: "f_ep01_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_b_new".into(),
        name: "Ep01.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024 * 1024 * 50,
        md5_checksum: "md5_ep01_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(CloudNode {
        id: "dir_b_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: drive.drive_id.clone(),
        name: "ShowB".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    });
    overlay.upsert(new_tvshow_node);
    overlay.upsert(new_ep01_node);

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_poster_old".into(),
            is_dir: false,
            old_path: Some("/ReplaceDrive/ShowA/poster.nfo".into()),
            new_path: None,
            old_parent_id: "dir_a".into(),
            old_name: "poster.nfo".into(),
            old_md5: "md5_poster_old".into(),
            old_size: 13,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_poster_new".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/ReplaceDrive/ShowA/poster.nfo".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(new_poster_node),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "dir_b_old".into(),
            is_dir: true,
            old_path: Some("/ReplaceDrive/ShowB".into()),
            new_path: None,
            old_parent_id: "old_parent_b".into(),
            old_name: "ShowB".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 2,
        },
        ResolvedCloudChange {
            file_id: "dir_b_new".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/ReplaceDrive/ShowB".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];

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
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert_eq!(stats.meta_downloaded, 2);
    assert_eq!(
        std::fs::read_to_string(show_a.join("poster.nfo")).unwrap(),
        "<new-poster/>"
    );
    assert_eq!(
        std::fs::read_to_string(show_b.join("tvshow.nfo")).unwrap(),
        "<new-tvshow/>"
    );
    assert!(std::fs::read_to_string(show_b.join("Ep01.strm"))
        .unwrap()
        .contains("Ep01.mkv"));
    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(".strmflow_stage_")
    });
    assert!(!leftover_stage, "staging directory must be cleaned up");

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_extension_wash_with_paired_orphan_gc_preserves_updated_nfo() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("wash_gc_nfo.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_a = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    std::fs::write(show_a.join("Ep01.strm"), "/mnt/GcDrive/ShowA/Ep01.mp4").unwrap();
    std::fs::write(show_a.join("Ep01.nfo"), "<old-ep01/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_gc", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/f_ep01_nfo",
            get(|| async { "<updated-ep01-nfo/>" }),
        );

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

    let acc = make_test_sa_account_with_token_uri("acc_gc", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let drive = make_cb_test_drive("drv_gc", &acc.id, "GcDrive");
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task("drv_gc", &strm_dir, &mount_dir);
    task.id = "task_gc".into();
    task.cloud_monitor_path = "/GcDrive".into();
    task.strm_exts = ".mp4,.mkv".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;
    task.enable_paired_orphan_gc = true;
    task.protect_subtitles_on_delete = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let overlay = StagedTreeOverlay::default();
    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_ep01".into(),
            is_dir: false,
            old_path: Some("/GcDrive/ShowA/Ep01.mp4".into()),
            new_path: Some("/GcDrive/ShowA/Ep01.mkv".into()),
            old_parent_id: "dir_a".into(),
            old_name: "Ep01.mp4".into(),
            old_md5: "md5_mp4".into(),
            old_size: 1024 * 1024 * 40,
            new_node: Some(CloudNode {
                id: "f_ep01".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir_a".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_mkv".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_ep01_nfo".into(),
            is_dir: false,
            old_path: Some("/GcDrive/ShowA/Ep01.nfo".into()),
            new_path: Some("/GcDrive/ShowA/Ep01.nfo".into()),
            old_parent_id: "dir_a".into(),
            old_name: "Ep01.nfo".into(),
            old_md5: "md5_old_nfo".into(),
            old_size: 11,
            new_node: Some(CloudNode {
                id: "f_ep01_nfo".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir_a".into(),
                name: "Ep01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 19,
                md5_checksum: "md5_new_nfo".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        },
    ];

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
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert!(!stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 1);
    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.meta_downloaded, 1);
    assert!(std::fs::read_to_string(show_a.join("Ep01.strm"))
        .unwrap()
        .contains("Ep01.mkv"));
    assert_eq!(
        std::fs::read_to_string(show_a.join("Ep01.nfo")).unwrap(),
        "<updated-ep01-nfo/>",
        "paired orphan GC must not wipe freshly downloaded Ep01.nfo"
    );

    coord.shutdown_log_writer().await;
}
