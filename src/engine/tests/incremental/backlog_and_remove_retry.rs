use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_incremental_backlog_overflow_defers_window_token_until_all_tasks_reconcile() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };

    async fn run_case(fail_task_b_mount: bool) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_inc_overflow_defer_{}_{}",
            fail_task_b_mount,
            Uuid::new_v4().simple()
        ));
        let strm_a = tmp_dir.join("strm_a");
        let strm_b = tmp_dir.join("strm_b");
        let mount_a = tmp_dir.join("mount_a");
        let mount_b = tmp_dir.join("mount_b");
        std::fs::create_dir_all(&strm_a).unwrap();
        std::fs::create_dir_all(&strm_b).unwrap();
        std::fs::create_dir_all(&mount_a).unwrap();
        std::fs::create_dir_all(&mount_b).unwrap();

        let db_dir = tmp_dir.join("db_data");
        std::fs::create_dir_all(&db_dir).unwrap();
        let db = Database::open(&db_dir.join("test.db")).unwrap();
        if fail_task_b_mount {
            let mut cfg = AppConfig::default();
            cfg.mount_checks.push(CloudStatusRule {
                id: "mc_ov_b".into(),
                name: "BrokenOvB".into(),
                enabled: true,
                sign_file: tmp_dir
                    .join("missing_ov_sign.txt")
                    .to_string_lossy()
                    .to_string(),
                sign_file_url: String::new(),
            });
            db.save_config(&cfg).await.unwrap();
        }

        let acc = GoogleAccount {
            id: "acc_ov".into(),
            name: "AccOv".into(),
            email: "ov@test.local".into(),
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
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive_id = "drv_inc_ov";
        let drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "OverflowDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_old".into(),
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

        let mut task_a = make_test_meta_task(drive_id, &strm_a, &mount_a);
        task_a.id = "task_ov_a".into();
        task_a.name = "TaskOvA".into();
        task_a.cloud_monitor_path = "/OverflowDrive/LibA".into();
        task_a.cloud_monitor_folder_id = "dir_a".into();
        task_a.download_missing_meta = false;

        let mut task_b = make_test_meta_task(drive_id, &strm_b, &mount_b);
        task_b.id = "task_ov_b".into();
        task_b.name = "TaskOvB".into();
        task_b.cloud_monitor_path = "/OverflowDrive/LibB".into();
        task_b.cloud_monitor_folder_id = "dir_b".into();
        task_b.download_missing_meta = false;
        db.upsert_task(&task_a).await.unwrap();
        db.upsert_task(&task_b).await.unwrap();

        let page_counter = Arc::new(AtomicUsize::new(0));
        let page_counter_srv = page_counter.clone();
        let db_for_srv = db.clone();
        let task_b_for_srv = task_b.clone();
        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "tok_ov",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_ov_base" })) }),
            )
            .route(
                "/files",
                get(move || {
                    let db_req = db_for_srv.clone();
                    let mut tb = task_b_for_srv.clone();
                    async move {
                        if fail_task_b_mount {
                            // Simulate mount dropping mid-rebuild before post-rebuild reconciliation.
                            tb.mount_check_group_id = "mc_ov_b".into();
                            let _ = db_req.upsert_task(&tb).await;
                        }
                        Json(serde_json::json!({
                            "files": [
                                {
                                    "id": "dir_a",
                                    "name": "LibA",
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "parents": [drive_id],
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                },
                                {
                                    "id": "ep_a",
                                    "name": "OvA.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["dir_a"],
                                    "size": "20971520",
                                    "md5Checksum": "md5_ova",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                },
                                {
                                    "id": "dir_b",
                                    "name": "LibB",
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "parents": [drive_id],
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                },
                                {
                                    "id": "ep_b",
                                    "name": "OvB.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["dir_b"],
                                    "size": "20971520",
                                    "md5Checksum": "md5_ovb",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            ]
                        }))
                    }
                }),
            )
            .route(
                "/changes",
                get(move |Query(params): Query<HashMap<String, String>>| {
                    let ctr = page_counter_srv.clone();
                    async move {
                        let pt = params.get("pageToken").cloned().unwrap_or_default();
                        if pt == "tok_ov_base" {
                            return Json(serde_json::json!({
                                "newStartPageToken": "tok_ov_final",
                                "changes": [{
                                    "fileId": "ep_b_win",
                                    "removed": false,
                                    "file": {
                                        "id": "ep_b_win",
                                        "name": "OvWinB.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_b"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ovwb",
                                        "modifiedTime": "2026-01-01T00:01:00Z",
                                        "trashed": false
                                    }
                                }]
                            }));
                        }
                        let p = ctr.fetch_add(1, Ordering::SeqCst) + 1;
                        Json(serde_json::json!({
                            "nextPageToken": format!("ov_p_{}", p),
                            "changes": []
                        }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        gdrive.set_test_drive_api_base(base_url);
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        if !fail_task_b_mount {
            let reports = coord
                .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
                .await
                .unwrap();
            srv.abort();
            assert_eq!(reports.len(), 2);
            assert!(strm_a.join("OvA.strm").exists());
            assert!(strm_b.join("OvB.strm").exists());
            assert!(strm_b.join("OvWinB.strm").exists());
            let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(drv_after.start_page_token, "tok_ov_final");
        } else {
            srv.abort();
            let sign_path = mount_b.join("sign_drop_during_rebuild.txt");
            std::fs::write(&sign_path, b"ok").unwrap();
            let mut cfg = db.load_config().unwrap();
            cfg.mount_checks[0].sign_file = sign_path.to_string_lossy().to_string();
            db.save_config(&cfg).await.unwrap();
            task_b.mount_check_group_id = "mc_ov_b".into();
            db.upsert_task(&task_b).await.unwrap();

            let sign_srv = sign_path.clone();
            let ctr2 = Arc::new(AtomicUsize::new(0));
            let ctr2_srv = ctr2.clone();
            let app2 = Router::new()
                .route(
                    "/token",
                    post(|| async {
                        Json(serde_json::json!({
                            "access_token": "tok_ov2",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        }))
                    }),
                )
                .route(
                    "/changes/startPageToken",
                    get(|| async { Json(serde_json::json!({ "startPageToken": "tok_ov_base" })) }),
                )
                .route(
                    "/files",
                    get(move || {
                        let sp = sign_srv.clone();
                        async move {
                            let _ = std::fs::remove_file(&sp);
                            Json(serde_json::json!({
                                "files": [
                                    {
                                        "id": "dir_a",
                                        "name": "LibA",
                                        "mimeType": "application/vnd.google-apps.folder",
                                        "parents": [drive_id],
                                        "modifiedTime": "2026-01-01T00:00:00Z",
                                        "trashed": false
                                    },
                                    {
                                        "id": "ep_a",
                                        "name": "OvA.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_a"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ova",
                                        "modifiedTime": "2026-01-01T00:00:00Z",
                                        "trashed": false
                                    },
                                    {
                                        "id": "dir_b",
                                        "name": "LibB",
                                        "mimeType": "application/vnd.google-apps.folder",
                                        "parents": [drive_id],
                                        "modifiedTime": "2026-01-01T00:00:00Z",
                                        "trashed": false
                                    },
                                    {
                                        "id": "ep_b",
                                        "name": "OvB.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_b"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ovb",
                                        "modifiedTime": "2026-01-01T00:00:00Z",
                                        "trashed": false
                                    }
                                ]
                            }))
                        }
                    }),
                )
                .route(
                    "/changes",
                    get(move |Query(params): Query<HashMap<String, String>>| {
                        let ctr = ctr2_srv.clone();
                        async move {
                            let pt = params.get("pageToken").cloned().unwrap_or_default();
                            if pt == "tok_ov_base" {
                                return Json(serde_json::json!({
                                    "newStartPageToken": "tok_ov_final",
                                    "changes": [{
                                        "fileId": "ep_b_win",
                                        "removed": false,
                                        "file": {
                                            "id": "ep_b_win",
                                            "name": "OvWinB.mkv",
                                            "mimeType": "video/x-matroska",
                                            "parents": ["dir_b"],
                                            "size": "20971520",
                                            "md5Checksum": "md5_ovwb",
                                            "modifiedTime": "2026-01-01T00:01:00Z",
                                            "trashed": false
                                        }
                                    }]
                                }));
                            }
                            let p = ctr.fetch_add(1, Ordering::SeqCst) + 1;
                            Json(serde_json::json!({
                                "nextPageToken": format!("ov_p2_{}", p),
                                "changes": []
                            }))
                        }
                    }),
                );
            let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr2 = listener2.local_addr().unwrap();
            let base2 = format!("http://{}", addr2);
            let srv2 = tokio::spawn(async move {
                let _ = axum::serve(listener2, app2).await;
            });
            coord
                .gdrive
                .set_test_token_uri_override(format!("{}/token", base2));
            coord.gdrive.set_test_drive_api_base(base2);

            let _ = coord
                .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
                .await
                .unwrap();
            srv2.abort();

            assert!(strm_a.join("OvA.strm").exists());
            assert!(!strm_b.join("OvB.strm").exists());
            let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(
                drv_after.start_page_token, "tok_ov_base",
                "overflow rebuild must keep pending_window_token deferred when any task fails"
            );
            assert!(
                db.get_node("ep_b_win").await.unwrap().is_none(),
                "deferred window change must remain uncommitted on task failure"
            );
        }

        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    run_case(false).await;
    run_case(true).await;
}

#[tokio::test]
async fn test_incremental_remove_file_failure_defers_token_preserves_db_and_recovers_on_retry() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_rm_fail_retry_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // On Unix/macOS, directories at file paths trigger EISDIR (retryable OS error); on Windows,
    // holding exclusive handles (`share_mode(0)`) triggers ERROR_SHARING_VIOLATION (os error 32).
    let blocked_strm = show_dir.join("DelTarget.strm");
    let blocked_meta = show_dir.join("del_meta.nfo");
    let blocked_moved_meta = show_dir.join("moved_old.nfo");
    #[cfg(not(windows))]
    {
        std::fs::create_dir_all(&blocked_strm).unwrap();
        std::fs::create_dir_all(&blocked_meta).unwrap();
        std::fs::create_dir_all(&blocked_moved_meta).unwrap();
    }
    #[cfg(windows)]
    let mut win_locks: Vec<std::fs::File> = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::write(&blocked_strm, b"/mnt/ShowA/DelTarget.mkv").unwrap();
        std::fs::write(&blocked_meta, b"<nfo/>").unwrap();
        std::fs::write(&blocked_moved_meta, b"<nfo/>").unwrap();
        [&blocked_strm, &blocked_meta, &blocked_moved_meta]
            .into_iter()
            .map(|p| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(p)
                    .unwrap()
            })
            .collect()
    };

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_rm".into(),
        name: "AccRm".into(),
        email: "rm@test.local".into(),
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

    let drive_id = "drv_rm";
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
        start_page_token: "tok_base".into(),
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

    let nodes = vec![
        CloudNode {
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
        },
        CloudNode {
            id: "f_strm".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "DelTarget.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 50,
            md5_checksum: "md5_strm".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "f_meta".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "del_meta.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "md5_meta".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "f_moved_meta".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "moved_old.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "md5_moved".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_rm".into();
    task.name = "TaskRm".into();
    task.download_missing_meta = false;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.protect_subtitles_on_delete = false;
    db.upsert_task(&task).await.unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_rm",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_next",
                    "changes": [
                        { "fileId": "f_strm", "removed": true },
                        { "fileId": "f_meta", "removed": true },
                        {
                            "fileId": "f_moved_meta",
                            "removed": false,
                            "file": {
                                "id": "f_moved_meta",
                                "name": "moved_new.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "128",
                                "md5Checksum": "md5_moved",
                                "modifiedTime": "2026-01-01T00:05:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    gdrive.set_test_drive_api_base(base_url);
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let reports1 = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(reports1.len(), 1);
    assert_eq!(reports1[0].strm_deleted, 0);
    assert_eq!(reports1[0].meta_deleted_or_gc, 0);
    assert_eq!(reports1[0].errors.len(), 3);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_base",
        "token must stay at base_token when remove_file fails"
    );
    assert!(
        db.get_node("f_strm").await.unwrap().is_some(),
        "gd_nodes must retain deleted node while token is deferred to avoid split-brain"
    );
    assert_eq!(
        db.get_node("f_moved_meta").await.unwrap().unwrap().name,
        "moved_old.nfo",
        "gd_nodes must retain old name while token is deferred"
    );

    // Run a second time while fault persists to verify consecutive deferral warning is logged.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    let logs: Vec<String> = coord
        .log_ring
        .lock()
        .iter()
        .map(|ev| ev.message.clone())
        .collect();
    assert!(
        logs.iter().any(|m| m.contains("已连续暂缓 2 次")),
        "repeated deferrals on the same base_token must emit a consecutive deferral warning"
    );

    // Clear the local faults so the next retry can delete all three files cleanly.
    #[cfg(not(windows))]
    {
        std::fs::remove_dir(&blocked_strm).unwrap();
        std::fs::remove_dir(&blocked_meta).unwrap();
        std::fs::remove_dir(&blocked_moved_meta).unwrap();
        std::fs::write(&blocked_strm, b"/mnt/ShowA/DelTarget.mkv").unwrap();
        std::fs::write(&blocked_meta, b"<nfo/>").unwrap();
        std::fs::write(&blocked_moved_meta, b"<nfo/>").unwrap();
    }
    #[cfg(windows)]
    {
        win_locks.clear();
    }

    let reports3 = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(reports3.len(), 1);
    assert!(reports3[0].errors.is_empty());
    assert_eq!(reports3[0].strm_deleted, 1);
    assert_eq!(reports3[0].meta_deleted_or_gc, 2);
    assert!(!blocked_strm.exists());
    assert!(!blocked_meta.exists());
    assert!(!blocked_moved_meta.exists());
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_next",
        "token must advance once faults clear and retry succeeds"
    );
    assert!(db.get_node("f_strm").await.unwrap().is_none());
    assert!(db.get_node("f_meta").await.unwrap().is_none());
    assert_eq!(
        db.get_node("f_moved_meta").await.unwrap().unwrap().name,
        "moved_new.nfo"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
