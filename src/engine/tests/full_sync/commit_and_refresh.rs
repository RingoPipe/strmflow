use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_full_sync_commit_preserves_concurrent_task_edit_and_does_not_resurrect_deleted() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("full_sync_scoped_status.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let drive = DriveRecord {
        drive_id: "drv_fs_scoped".into(),
        account_id: "acc_fs_scoped".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_account(&GoogleAccount {
        id: "acc_fs_scoped".into(),
        name: "Acc".into(),
        email: "fs@example.com".into(),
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
    })
    .await
    .unwrap();
    db.upsert_drive(&drive).await.unwrap();
    db.upsert_node(&CloudNode {
        drive_id: drive.drive_id.clone(),
        id: "dir_movies".into(),
        parent_id: drive.drive_id.clone(),
        name: "Movies".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 100,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        drive_id: drive.drive_id.clone(),
        id: "vid_1".into(),
        parent_id: "dir_movies".into(),
        name: "Film.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: "abc".into(),
        modified_time: 100,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();

    let strm_dir_edit = tmp.path().join("strm_edit");
    std::fs::create_dir_all(&strm_dir_edit).unwrap();
    let task_edit = SyncTask {
        id: "task_fs_edit".into(),
        name: "Before Edit".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir_edit.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 2,
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://cdn.example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 100,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task_edit).await.unwrap();

    // Hold drive commit lock so full sync finishes scanning and pauses right before status commit
    let commit_guard = coord.lock_for_drive(&drive.drive_id).lock_owned().await;
    let coord_bg = coord.clone();
    let edit_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync_locked(crate::engine::full_sync::FullSyncLockedReq {
                task_id: "task_fs_edit",
                mode: SyncTriggerMode::FullTree,
                refresh_cloud_tree_first: false,
                dry_run: false,
                duplicate_policy: DuplicateStrmPolicy::Skip,
                mode_override: None,
                skip_empty_history: false,
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(3), async {
        while !coord
            .list_active_jobs()
            .iter()
            .any(|j| j.target_name == "Before Edit")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("full sync should load task snapshot and register job before blocking on drive lock");

    let mut edited_live = task_edit.clone();
    edited_live.name = "After Concurrent Edit".into();
    edited_live.cloud_base_url = "https://updated.example.com".into();
    db.upsert_task(&edited_live).await.unwrap();

    drop(commit_guard);
    let edit_stats = edit_handle.await.unwrap().unwrap();
    assert_eq!(edit_stats.strm_created, 1);

    let live_after_edit = db.get_task("task_fs_edit").await.unwrap().unwrap();
    assert_eq!(live_after_edit.name, "After Concurrent Edit");
    assert_eq!(
        live_after_edit.cloud_base_url,
        "https://updated.example.com"
    );
    assert!(live_after_edit.last_run_at.is_some());
    assert!(live_after_edit.last_status.contains("+1"));

    // Repeat with task deletion while full sync is paused before commit
    let strm_dir_del = tmp.path().join("strm_del");
    std::fs::create_dir_all(&strm_dir_del).unwrap();
    let mut task_del = task_edit;
    task_del.id = "task_fs_del".into();
    task_del.name = "Will Delete".into();
    task_del.strm_output_dir = strm_dir_del.to_string_lossy().to_string();
    db.upsert_task(&task_del).await.unwrap();

    let commit_guard_del = coord.lock_for_drive(&drive.drive_id).lock_owned().await;
    let coord_bg_del = coord.clone();
    let del_handle = tokio::spawn(async move {
        coord_bg_del
            .run_task_full_sync_locked(crate::engine::full_sync::FullSyncLockedReq {
                task_id: "task_fs_del",
                mode: SyncTriggerMode::FullTree,
                refresh_cloud_tree_first: false,
                dry_run: false,
                duplicate_policy: DuplicateStrmPolicy::Skip,
                mode_override: None,
                skip_empty_history: false,
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(3), async {
        while !coord
            .list_active_jobs()
            .iter()
            .any(|j| j.target_name == "Will Delete")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("full sync should load task snapshot and register job before blocking on drive lock");

    db.delete_task("task_fs_del").await.unwrap();
    drop(commit_guard_del);
    let _ = del_handle.await.unwrap().unwrap();
    assert!(db.get_task("task_fs_del").await.unwrap().is_none());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_full_tree_refresh_and_self_heal_reconcile_sibling_tasks_before_advancing_token() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };

    #[derive(Clone, Copy)]
    enum Scenario {
        RefreshHealthy,
        RefreshSiblingMountBroken,
        BacklogOverflowSelfHeal,
        Http410SelfHeal,
    }

    async fn run_scenario(scenario: Scenario) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_fs_sibling_reconcile_{}",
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

        let stale_b = strm_b.join("ShowB").join("StaleB.strm");
        std::fs::write(&stale_b, "/mnt/ShowB/StaleB.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        if matches!(scenario, Scenario::RefreshSiblingMountBroken) {
            let mut cfg = AppConfig::default();
            cfg.mount_checks.push(CloudStatusRule {
                id: "mc_sib_broken".into(),
                name: "BrokenSiblingMount".into(),
                enabled: true,
                sign_file: tmp_dir
                    .join("no_such_sign.txt")
                    .to_string_lossy()
                    .to_string(),
                sign_file_url: String::new(),
            });
            db.save_config(&cfg).await.unwrap();
        }

        let acc = GoogleAccount {
            id: "acc_fs_sib".into(),
            name: "AccFsSib".into(),
            email: "fs_sib@test.local".into(),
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

        let drive_id = "drv_fs_sib";
        let drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "SharedMedia".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_old".into(),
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

        let seed_dir = CloudNode {
            id: "dir_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "LibA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.replace_drive_tree(&drive, &[seed_dir]).await.unwrap();

        let mut task_a = make_test_meta_task(drive_id, &strm_a, &mount_a);
        task_a.id = "task_a".into();
        task_a.name = "TaskA".into();
        task_a.cloud_monitor_path = "/SharedMedia/LibA".into();
        task_a.cloud_monitor_folder_id = "dir_a".into();
        task_a.download_missing_meta = false;

        let mut task_b = make_test_meta_task(drive_id, &strm_b, &mount_b);
        task_b.id = "task_b".into();
        task_b.name = "TaskB".into();
        task_b.cloud_monitor_path = "/SharedMedia/LibB".into();
        task_b.cloud_monitor_folder_id = "dir_b".into();
        task_b.download_missing_meta = false;
        if matches!(scenario, Scenario::RefreshSiblingMountBroken) {
            task_b.mount_check_group_id = "mc_sib_broken".into();
        }
        db.upsert_task(&task_a).await.unwrap();
        db.upsert_task(&task_b).await.unwrap();

        let overflow_pages = Arc::new(AtomicUsize::new(0));
        let overflow_pages_srv = overflow_pages.clone();
        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "tok_fs_sib",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_rebuilt" })) }),
            )
            .route(
                "/files",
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
                                "id": "ep_a",
                                "name": "EpA.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_a"],
                                "size": "20971520",
                                "md5Checksum": "md5_a",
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
                                "id": "ep_b",
                                "name": "EpB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_b"],
                                "size": "20971520",
                                "md5Checksum": "md5_b",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/changes",
                get(move |Query(params): Query<HashMap<String, String>>| {
                    let overflow_pages_req = overflow_pages_srv.clone();
                    async move {
                        let pt = params.get("pageToken").cloned().unwrap_or_default();
                        if pt == "tok_rebuilt" {
                            return (
                                axum::http::StatusCode::OK,
                                Json(serde_json::json!({
                                    "newStartPageToken": "tok_win_final",
                                    "changes": [{
                                        "fileId": "ep_b_win",
                                        "removed": false,
                                        "file": {
                                            "id": "ep_b_win",
                                            "name": "WindowEpB.mkv",
                                            "mimeType": "video/x-matroska",
                                            "parents": ["show_b"],
                                            "size": "20971520",
                                            "md5Checksum": "md5_b_win",
                                            "modifiedTime": "2026-01-01T00:02:00Z",
                                            "trashed": false
                                        }
                                    }]
                                })),
                            );
                        }
                        match scenario {
                            Scenario::Http410SelfHeal => (
                                axum::http::StatusCode::GONE,
                                Json(serde_json::json!({
                                    "error": { "code": 410, "message": "Invalid pageToken" }
                                })),
                            ),
                            Scenario::BacklogOverflowSelfHeal => {
                                let p = overflow_pages_req.fetch_add(1, Ordering::SeqCst) + 1;
                                (
                                    axum::http::StatusCode::OK,
                                    Json(serde_json::json!({
                                        "nextPageToken": format!("overflow_page_{}", p),
                                        "changes": []
                                    })),
                                )
                            }
                            _ => (
                                axum::http::StatusCode::OK,
                                Json(serde_json::json!({
                                    "newStartPageToken": "tok_old",
                                    "changes": []
                                })),
                            ),
                        }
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

        let refresh_first = matches!(
            scenario,
            Scenario::RefreshHealthy | Scenario::RefreshSiblingMountBroken
        );
        let stats = coord
            .run_task_full_sync_locked(crate::engine::full_sync::FullSyncLockedReq {
                task_id: "task_a",
                mode: SyncTriggerMode::FullTree,
                refresh_cloud_tree_first: refresh_first,
                dry_run: false,
                duplicate_policy: DuplicateStrmPolicy::Skip,
                mode_override: None,
                skip_empty_history: false,
            })
            .await
            .unwrap();
        srv.abort();

        assert_eq!(stats.strm_created, 1);
        assert!(strm_a.join("ShowA").join("EpA.strm").exists());

        let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
        if matches!(scenario, Scenario::RefreshSiblingMountBroken) {
            assert_eq!(
                drv_after.start_page_token, "tok_rebuilt",
                "pending_window_token must remain deferred when sibling mount health check fails"
            );
            assert!(
                stale_b.exists(),
                "unhealthy sibling task must remain untouched"
            );
            assert!(
                db.get_node("ep_b_win").await.unwrap().is_none(),
                "deferred window change must not commit when sibling failed"
            );
        } else {
            assert_eq!(
                drv_after.start_page_token, "tok_win_final",
                "pending_window_token must commit after triggering task and sibling reconcile"
            );
            assert!(
                strm_b.join("ShowB").join("EpB.strm").exists(),
                "sibling task B must be reconciled against rebuilt tree"
            );
            assert!(
                strm_b.join("ShowB").join("WindowEpB.strm").exists(),
                "sibling task B must receive deferred window changes"
            );
            assert!(
                !stale_b.exists(),
                "stale STRM in sibling task B must be cleaned up"
            );
            assert!(db.get_node("ep_b_win").await.unwrap().is_some());
        }

        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    run_scenario(Scenario::RefreshHealthy).await;
    run_scenario(Scenario::RefreshSiblingMountBroken).await;
    run_scenario(Scenario::BacklogOverflowSelfHeal).await;
    run_scenario(Scenario::Http410SelfHeal).await;
}

#[tokio::test]
async fn test_full_sync_overlapping_mapping_roots_deduplicates_orphans_and_binds_deepest_meta_root()
{
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("overlap_roots.db")).unwrap();
    let cfg = db.load_config().unwrap();
    let strm_dir = tmp_dir.path().join("strm_overlap");
    let nested_dir = strm_dir.join("Movies");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let root_keep = strm_dir.join("RootKeep.strm");
    let nested_keep = nested_dir.join("NestedKeep.strm");
    let stale_root = strm_dir.join("StaleRoot.strm");
    let stale_nested = nested_dir.join("StaleNested.strm");
    let nested_only_meta = nested_dir.join("NestedOnly.nfo");
    std::fs::write(&root_keep, "/mnt/RootKeep.mkv").unwrap();
    std::fs::write(&nested_keep, "/mnt/Movies/NestedKeep.mkv").unwrap();
    std::fs::write(&stale_root, "/mnt/StaleRoot.mkv").unwrap();
    std::fs::write(&stale_nested, "/mnt/Movies/StaleNested.mkv").unwrap();
    std::fs::write(&nested_only_meta, "<nested_only/>").unwrap();

    // Direct orphan scan check with parent listed before child root.
    let expected_strms: crate::path_utils::PathLookupSet = [root_keep.clone(), nested_keep.clone()]
        .into_iter()
        .collect();
    let expected_metas = crate::path_utils::PathLookupSet::new();
    let meta_exts: std::collections::HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let ctrl = crate::job_control::JobControl::new();
    let (scan_res, cancelled) = SyncCoordinator::scan_orphan_files_blocking(
        &[
            (strm_dir.clone(), "/OverlapDrive/Library".to_string()),
            (
                nested_dir.clone(),
                "/OverlapDrive/Library/Movies".to_string(),
            ),
        ],
        &expected_strms,
        &expected_metas,
        &meta_exts,
        &ctrl,
    );
    assert!(!cancelled);
    assert_eq!(scan_res.stale_strms.len(), 2);
    let nested_stale_hits: Vec<&(PathBuf, PathBuf)> = scan_res
        .stale_strms
        .iter()
        .filter(|(p, _)| p == &stale_nested)
        .collect();
    assert_eq!(
        nested_stale_hits.len(),
        1,
        "nested stale STRM must appear exactly once in stale_strms"
    );
    assert_eq!(
        nested_stale_hits[0].1, nested_dir,
        "nested stale STRM must bind to the deepest matching mapping root"
    );
    assert_eq!(
        scan_res.local_only_metas.len(),
        1,
        "nested local-only metadata must appear exactly once"
    );
    assert_eq!(scan_res.local_only_metas[0].local_path, nested_only_meta);
    assert_eq!(
        scan_res.local_only_metas[0].cloud_path,
        "/OverlapDrive/Library/Movies"
    );
    assert_eq!(scan_res.local_only_metas[0].rel_path, "NestedOnly.nfo");

    // End-to-end full sync check for strm_deleted, downstream events, and delete ledger.
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = make_test_sa_account("acc_overlap", "proj_overlap", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_overlap".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "OverlapDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_overlap_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 4,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_library".into(),
                drive_id: "drv_overlap".into(),
                parent_id: "drv_overlap".into(),
                name: "Library".into(),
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
                id: "dir_movies".into(),
                drive_id: "drv_overlap".into(),
                parent_id: "dir_library".into(),
                name: "Movies".into(),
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
                id: "vid_root_keep".into(),
                drive_id: "drv_overlap".into(),
                parent_id: "dir_library".into(),
                name: "RootKeep.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_root_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_nested_keep".into(),
                drive_id: "drv_overlap".into(),
                parent_id: "dir_movies".into(),
                name: "NestedKeep.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_nested_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_overlap", &strm_dir, &mount_dir);
    task.id = "task_overlap".into();
    task.download_missing_meta = false;
    task.local_only_policy = MetaLocalOnlyPolicy::KeepLocal;
    task.circuit_breaker_enabled = false;
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/OverlapDrive/Library".into(),
            cloud_folder_id: "dir_library".into(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/OverlapDrive/Library/Movies".into(),
            cloud_folder_id: "dir_movies".into(),
            strm_sub_dir: "Movies".into(),
            local_mount_path: String::new(),
        },
    ];
    db.upsert_task(&task).await.unwrap();

    let (stats, pending_downstream) = coord
        .run_task_full_sync_body_inner(
            task.clone(),
            cfg,
            SyncTriggerMode::FullTree,
            false,
            DuplicateStrmPolicy::Skip,
            None,
            false,
            None,
            None,
            false,
            None,
        )
        .await
        .unwrap();

    assert_eq!(stats.strm_deleted, 2);
    assert!(!stale_nested.exists());
    assert!(!stale_root.exists());
    assert!(nested_keep.exists());
    assert!(root_keep.exists());
    assert!(nested_only_meta.exists());

    let downstream = pending_downstream.expect("downstream events should be emitted for deletes");
    let delete_events: Vec<&DownstreamChangeEvent> = downstream
        .downstream_events
        .iter()
        .filter(|e| e.action == "delete" && e.media_kind == "strm")
        .collect();
    assert_eq!(
        delete_events.len(),
        2,
        "overlapping roots must emit one delete event per stale STRM"
    );
    let nested_event_count = delete_events
        .iter()
        .filter(|e| e.local_path == stale_nested.to_string_lossy())
        .count();
    assert_eq!(
        nested_event_count, 1,
        "nested stale STRM must appear once in downstream events"
    );
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        2,
        "delete ledger must record 2 unique deletes rather than duplicating nested roots"
    );
    coord.shutdown_log_writer().await;
}
