use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;

#[tokio::test]
async fn test_bulk_dedupe_reconciles_all_enabled_tasks_and_defers_window_token_until_healthy() {
    use axum::{
        routing::{get, patch, post},
        Json, Router,
    };

    async fn run_case(fail_task_b_mount: bool) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_bulk_dedupe_reconcile_{}_{}",
            fail_task_b_mount,
            Uuid::new_v4().simple()
        ));
        let strm_a = tmp_dir.join("strm_a");
        let strm_b = tmp_dir.join("strm_b");
        let mount_a = tmp_dir.join("mount_a");
        let mount_b = tmp_dir.join("mount_b");
        std::fs::create_dir_all(strm_a.join("ShowA")).unwrap();
        std::fs::create_dir_all(strm_b.join("ShowB")).unwrap();
        std::fs::create_dir_all(&mount_a).unwrap();
        std::fs::create_dir_all(&mount_b).unwrap();

        let stale_a = strm_a.join("ShowA").join("StaleA.strm");
        let stale_b = strm_b.join("ShowB").join("StaleB.strm");
        std::fs::write(&stale_a, "/mnt/ShowA/StaleA.mkv").unwrap();
        std::fs::write(&stale_b, "/mnt/ShowB/StaleB.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let mut cfg = AppConfig::default();
        if fail_task_b_mount {
            cfg.mount_checks.push(CloudStatusRule {
                id: "mc_broken_b".into(),
                name: "BrokenMountB".into(),
                enabled: true,
                sign_file: tmp_dir
                    .join("missing_sign_file.txt")
                    .to_string_lossy()
                    .to_string(),
                sign_file_url: String::new(),
            });
            db.save_config(&cfg).await.unwrap();
        }

        let acc = make_oauth_account(
            "acc_bulk_dedupe",
            "WritableBulkAcc",
            "bulk@test.local",
            false,
        );
        db.upsert_account(&acc).await.unwrap();

        let drive_id = "drv_bulk_dedupe";
        let mut drive = make_drive_record(drive_id, &acc.id, "BulkTeamDrive", "tok_init");
        drive.pull_concurrency_mode = "manual".into();
        drive.pull_concurrency = 1;
        drive.pull_stream_cap = 1;
        db.upsert_drive(&drive).await.unwrap();

        let mk_dir = |id: &str, pid: &str, name: &str| make_dir_node(drive_id, id, pid, name, 10);
        let mk_file = |id: &str, pid: &str, name: &str, md5: &str| {
            make_file_node(drive_id, id, pid, name, 20 * 1024 * 1024, md5, 10)
        };

        let mut initial_nodes = vec![
            mk_dir("dir_a", drive_id, "LibA"),
            mk_dir("show_a", "dir_a", "ShowA"),
            mk_dir("dir_b", drive_id, "LibB"),
            mk_dir("show_b", "dir_b", "ShowB"),
            mk_dir("dir_dup", drive_id, "DupPool"),
        ];
        // 500 identical duplicate pairs trigger the bulk >=500 ops tree-rebuild path.
        for i in 0..500 {
            let name = format!("Dup{:03}.mkv", i);
            let md5 = format!("md5_dup_{:03}", i);
            initial_nodes.push(mk_file(&format!("keep_{:03}", i), "dir_dup", &name, &md5));
            initial_nodes.push(mk_file(&format!("trash_{:03}", i), "dir_dup", &name, &md5));
        }
        db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

        let mut task_a = make_test_meta_task(drive_id, &strm_a, &mount_a);
        task_a.id = "task_bulk_a".into();
        task_a.name = "BulkTaskA".into();
        task_a.cloud_monitor_path = "/BulkTeamDrive/LibA".into();
        task_a.cloud_monitor_folder_id = "dir_a".into();
        task_a.download_missing_meta = false;

        let mut task_b = make_test_meta_task(drive_id, &strm_b, &mount_b);
        task_b.id = "task_bulk_b".into();
        task_b.name = "BulkTaskB".into();
        task_b.cloud_monitor_path = "/BulkTeamDrive/LibB".into();
        task_b.cloud_monitor_folder_id = "dir_b".into();
        task_b.download_missing_meta = false;
        if fail_task_b_mount {
            task_b.mount_check_group_id = "mc_broken_b".into();
        }
        db.upsert_task(&task_a).await.unwrap();
        db.upsert_task(&task_b).await.unwrap();

        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "tok_bulk",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/drive/v3/files/:id",
                patch(|| async { Json(serde_json::json!({ "id": "ok", "trashed": true })) }),
            )
            .route(
                "/drive/v3/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_500" })) }),
            )
            .route(
                "/drive/v3/files",
                get(move || async move {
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
                                "id": "show_a",
                                "name": "ShowA",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": ["dir_a"],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "ep_a_new",
                                "name": "CleanA.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_a"],
                                "size": "20971520",
                                "md5Checksum": "md5_a_new",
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
                                "id": "show_b",
                                "name": "ShowB",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": ["dir_b"],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "ep_b_new",
                                "name": "CleanB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_b"],
                                "size": "20971520",
                                "md5Checksum": "md5_b_new",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_505",
                        "changes": [{
                            "fileId": "ep_b_win",
                            "removed": false,
                            "file": {
                                "id": "ep_b_win",
                                "name": "WindowB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_b"],
                                "size": "20971520",
                                "md5Checksum": "md5_b_win",
                                "modifiedTime": "2026-01-01T00:01:00Z",
                                "trashed": false
                            }
                        }]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        let rep = coord
            .reconcile_drive_duplicates(
                drive_id,
                &DriveDedupeOptions {
                    dry_run: false,
                    concurrency: 16,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(rep.identical_files_trashed, 500);
        assert!(
            strm_a.join("ShowA").join("CleanA.strm").exists(),
            "healthy task A must be reconciled after bulk dedupe"
        );
        assert!(
            !stale_a.exists(),
            "stale STRM in task A must be removed during bulk dedupe reconciliation"
        );

        let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
        if fail_task_b_mount {
            assert_eq!(
                drv_after.start_page_token, "tok_500",
                "pending_window_token must stay deferred when a sibling task fails mount health"
            );
            assert!(
                stale_b.exists(),
                "unhealthy task B must not be modified when mount check fails"
            );
            assert!(
                db.get_node("ep_b_win").await.unwrap().is_none(),
                "deferred window change must not be committed to gd_nodes when task B failed"
            );
        } else {
            assert_eq!(
                drv_after.start_page_token, "tok_505",
                "pending_window_token must commit after all enabled tasks reconcile cleanly"
            );
            assert!(strm_b.join("ShowB").join("CleanB.strm").exists());
            assert!(strm_b.join("ShowB").join("WindowB.strm").exists());
            assert!(!stale_b.exists());
            assert!(db.get_node("ep_b_win").await.unwrap().is_some());
        }

        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    run_case(false).await;
    run_case(true).await;
}
