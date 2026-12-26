mod ancestor_pruning_bench {
    use super::super::*;
    use crate::db::Database;
    use crate::gdrive::{DriveChangeEntry, GoogleDriveHub};
    use crate::integrations::{
        optimize_deep_refresh_paths, optimize_downstream_events, IntegrationDispatcher,
    };
    use chrono::Utc;
    use std::collections::HashSet;

    impl SyncCoordinator {
        async fn commit_incremental_batch_cas(
            &self,
            drive_id: &str,
            window: &mut StagedIncrementalWindow,
            uploaded_meta_nodes: Vec<CloudNode>,
            pending_approval_batches: Vec<PendingApprovalBatch>,
            delete_events: Vec<crate::db::IncrementalDeleteEvent>,
        ) -> Result<bool> {
            apply_commit::commit_incremental_batch_cas(
                self,
                drive_id,
                window,
                uploaded_meta_nodes,
                pending_approval_batches,
                delete_events,
            )
            .await
        }

        async fn persist_incremental_task_updates(
            &self,
            task_updates: Vec<(SyncTask, SyncExecutionStats)>,
            skip_history: bool,
        ) -> Result<()> {
            task_plan::persist_incremental_task_updates(self, task_updates, skip_history).await
        }

        async fn run_drive_incremental_sync_with_outcome(
            &self,
            drive_id: &str,
            trigger_source: &str,
            dry_run: bool,
            existing_job_id: Option<&str>,
            parent_ctrl: Option<&JobControl>,
        ) -> Result<IncrementalSyncOutcome> {
            run_drive_incremental_sync_with_outcome(
                self,
                drive_id,
                trigger_source,
                dry_run,
                existing_job_id,
                parent_ctrl,
            )
            .await
        }
    }

    #[tokio::test]
    #[ignore]
    async fn bench_ancestor_pruning_5000_paths() {
        const DIR_ANCESTORS: usize = 1_000;
        const CHILD_PATHS: usize = 4_000;

        let mut downstream_events = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            downstream_events.push(DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: format!("/Drive/Shows/Show{:04}", i),
                local_path: format!("/Media/Shows/Show{:04}", i),
                file_size: 0,
            });
        }
        for i in 0..CHILD_PATHS {
            let (cloud_rel_path, local_path) = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                (
                    format!("/Drive/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i),
                    format!("/Media/Shows/Show{:04}/Season 1/E{:04}.strm", d, i),
                )
            } else {
                (
                    format!("/Drive/Movies/Movie{:04}/Feature.mkv", i),
                    format!("/Media/Movies/Movie{:04}/Feature.strm", i),
                )
            };
            downstream_events.push(DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path,
                local_path,
                file_size: 1024,
            });
        }

        let protected = vec!["/Media/Shows".to_string(), "/Media/Movies".to_string()];
        let t0 = Instant::now();
        let opt_events = optimize_downstream_events(&downstream_events, &protected);
        let events_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(opt_events.len(), DIR_ANCESTORS + CHILD_PATHS / 2);

        let mut deep_paths = HashSet::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            deep_paths.insert(format!("/Media/Shows/Show{:04}", i));
        }
        for i in 0..CHILD_PATHS {
            if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                deep_paths.insert(format!("/Media/Shows/Show{:04}/Season 1/E{:04}.strm", d, i));
            } else {
                deep_paths.insert(format!("/Media/Movies/Movie{:04}/Feature.strm", i));
            }
        }
        let t1 = Instant::now();
        let opt_deep = optimize_deep_refresh_paths(&deep_paths, &protected);
        let deep_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!(!opt_deep.is_empty());

        let rclone_target = RcloneTarget {
            id: "rc-bench".into(),
            name: "RC-Bench".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        };
        let mut rclone_hints = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            rclone_hints.push(RcloneRefreshHint {
                path: format!("/Shows/Show{:04}", i),
                is_dir: true,
                is_deleted: false,
            });
        }
        for i in 0..CHILD_PATHS {
            let path = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                format!("/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i)
            } else {
                format!("/Movies/Movie{:04}/Feature.mkv", i)
            };
            rclone_hints.push(RcloneRefreshHint {
                path,
                is_dir: false,
                is_deleted: false,
            });
        }
        let t2 = Instant::now();
        let planned_rclone =
            IntegrationDispatcher::plan_rclone_refreshes(&[], &rclone_target, &rclone_hints);
        let rclone_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert!(!planned_rclone.is_empty());

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench.db")).unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv-bench".into(),
            account_id: String::new(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "BenchDrive".into(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok-1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .await
        .unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let mut staged_deleted = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            staged_deleted.push(StagedChange {
                entry: DriveChangeEntry {
                    file_id: format!("dir-{}", i),
                    removed_or_trashed: true,
                    node: None,
                },
                is_dir: true,
                old_path: Some(format!("/Shows/Show{:04}", i)),
                old_parent_id: "root".into(),
                old_name: format!("Show{:04}", i),
                old_md5: String::new(),
                old_size: 0,
            });
        }
        for i in 0..CHILD_PATHS {
            let old_path = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                format!("/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i)
            } else {
                format!("/Movies/Movie{:04}/Feature.mkv", i)
            };
            staged_deleted.push(StagedChange {
                entry: DriveChangeEntry {
                    file_id: format!("file-{}", i),
                    removed_or_trashed: true,
                    node: None,
                },
                is_dir: false,
                old_path: Some(old_path),
                old_parent_id: "p".into(),
                old_name: format!("E{:04}.mkv", i),
                old_md5: String::new(),
                old_size: 1024,
            });
        }
        let mut overlay = StagedTreeOverlay::default();
        let t3 = Instant::now();
        let res = coord
            .resolve_staged_changes_pass3(
                "drv-bench",
                "tok-1",
                &mut overlay,
                Vec::new(),
                staged_deleted,
                &[],
            )
            .await
            .unwrap()
            .unwrap();
        let pass3_ms = t3.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(res.resolved_changes.len(), DIR_ANCESTORS + CHILD_PATHS / 2);

        println!(
            "BENCH_RESULTS optimize_downstream_events={:.3}ms optimize_deep_refresh_paths={:.3}ms plan_rclone_refreshes={:.3}ms resolve_staged_changes_pass3={:.3}ms",
            events_ms, deep_ms, rclone_ms, pass3_ms
        );
    }

    #[tokio::test]
    async fn test_commit_incremental_batch_cas_preserves_task_edit_and_non_resurrection() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_commit.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 5.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let acc = GoogleAccount {
            id: "acc-inc-commit".into(),
            name: "Acc".into(),
            email: "inc@example.com".into(),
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
        let drive = DriveRecord {
            drive_id: "drv-inc-commit".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();

        let make_task = |id: &str, name: &str| SyncTask {
            id: id.into(),
            name: name.into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: tmp.path().join("strm-orig").to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 4,
            meta_download_cap: 4,
            meta_upload_streams: 2,
            meta_upload_cap: 2,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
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
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };

        let mut stale_edited = make_task("task-edited", "Original Name");
        let mut stale_deleted = make_task("task-deleted", "To Be Deleted");
        db.upsert_task(&stale_edited).await.unwrap();
        db.upsert_task(&stale_deleted).await.unwrap();

        // Simulate concurrent user edit on task-edited and deletion of task-deleted before commit
        let mut live_edited = stale_edited.clone();
        live_edited.name = "Concurrently Edited Name".into();
        live_edited.strm_output_dir = tmp.path().join("strm-edited").to_string_lossy().to_string();
        db.upsert_task(&live_edited).await.unwrap();
        db.delete_task(&stale_deleted.id).await.unwrap();

        let run_at = Utc::now();
        stale_edited.last_run_at = Some(run_at);
        stale_edited.last_status = "ManualIncremental: +3 / ~0 / -0 STRM".into();
        stale_deleted.last_run_at = Some(run_at);
        stale_deleted.last_status = "ManualIncremental: +1 / ~0 / -0 STRM".into();

        let mut window = StagedIncrementalWindow {
            drive: drive.clone(),
            acc,
            base_token: "tok-1".into(),
            new_token: "tok-2".into(),
            overlay: StagedTreeOverlay::default(),
            resolved_changes: vec![],
            defer_token_advance: false,
            rclone_hints: vec![],
            alist_refresh_paths: vec![],
            deferred_rclone_alist: false,
        };
        let committed = coord
            .commit_incremental_batch_cas(&drive.drive_id, &mut window, vec![], vec![], vec![])
            .await
            .unwrap();
        assert!(committed);
        coord
            .persist_incremental_task_updates(
                vec![
                    (
                        stale_edited,
                        SyncExecutionStats {
                            task_id: "task-edited".into(),
                            task_name: "Original Name".into(),
                            mode: "ManualIncremental".into(),
                            strm_created: 3,
                            ..Default::default()
                        },
                    ),
                    (
                        stale_deleted,
                        SyncExecutionStats {
                            task_id: "task-deleted".into(),
                            task_name: "To Be Deleted".into(),
                            mode: "ManualIncremental".into(),
                            strm_created: 1,
                            ..Default::default()
                        },
                    ),
                ],
                false,
            )
            .await
            .unwrap();

        let after_edit = db.get_task("task-edited").await.unwrap().unwrap();
        assert_eq!(after_edit.name, "Concurrently Edited Name");
        assert_eq!(after_edit.strm_output_dir, live_edited.strm_output_dir);
        assert_eq!(after_edit.last_run_at, Some(run_at));
        assert_eq!(
            after_edit.last_status,
            "ManualIncremental: +3 / ~0 / -0 STRM"
        );
        assert!(db.get_task("task-deleted").await.unwrap().is_none());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_deferred_window_upserts_uploaded_meta_nodes_and_skips_deletes_ledger_approvals() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_defer_meta.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 5.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let acc = GoogleAccount {
            id: "acc-defer".into(),
            name: "Acc".into(),
            email: "defer@example.com".into(),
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
        let drive = DriveRecord {
            drive_id: "drv-defer".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.upsert_node(&CloudNode {
            id: "f-keep-until-commit".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "KeepMe.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5-keep".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        let uploaded_node = CloudNode {
            id: "f-uploaded-nfo".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "KeepMe.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 42,
            md5_checksum: "md5-up".into(),
            modified_time: 200,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let approval = PendingApprovalBatch {
            id: "appr-defer".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-defer".into(),
            task_name: "DeferTask".into(),
            created_at: Utc::now(),
            reason: "blocked".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/KeepMe.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        let del_ev = crate::db::IncrementalDeleteEvent {
            task_id: "task-defer".into(),
            net_deletes: 2,
            recorded_at: Utc::now().timestamp(),
            window_secs: 3600,
        };

        let mut overlay = StagedTreeOverlay::default();
        overlay.mark_deleted_file("f-keep-until-commit".into());
        let mut window = StagedIncrementalWindow {
            drive: drive.clone(),
            acc,
            base_token: "tok-1".into(),
            new_token: "tok-2".into(),
            overlay,
            resolved_changes: vec![],
            defer_token_advance: true,
            rclone_hints: vec![],
            alist_refresh_paths: vec![],
            deferred_rclone_alist: false,
        };

        let committed = coord
            .commit_incremental_batch_cas(
                &drive.drive_id,
                &mut window,
                vec![uploaded_node.clone()],
                vec![approval],
                vec![del_ev],
            )
            .await
            .unwrap();
        assert!(committed);

        // Cursor must stay at base_token, existing node must not be deleted, uploaded_meta_nodes
        // and already-executed disk delete_events must be persisted, and approvals must be skipped
        // until commit.
        assert_eq!(
            db.get_drive(&drive.drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok-1"
        );
        assert!(db.get_node("f-uploaded-nfo").await.unwrap().is_some());
        assert!(db.get_node("f-keep-until-commit").await.unwrap().is_some());
        assert!(db.list_pending_approvals().await.unwrap().is_empty());
        assert_eq!(
            coord.recent_task_delete_count("task-defer").await.unwrap(),
            2
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_local_strm_write_and_delete_errors_defer_cursor_and_recover_on_retry() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_disk_err.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        let strm_dir = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        // Inject a cross-platform local write error by placing a directory at the target STRM path,
        // and a cross-platform local delete error by placing a directory at the deleted STRM path.
        let blocked_create_strm = strm_dir.join("NewMovie.strm");
        let blocked_delete_strm = strm_dir.join("OldMovie.strm");
        std::fs::create_dir_all(&blocked_create_strm).unwrap();
        std::fs::create_dir_all(&blocked_delete_strm).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_disk", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(json!({
                        "newStartPageToken": "tok_2",
                        "changes": [
                            { "fileId": "f_old", "removed": true },
                            {
                                "fileId": "f_new",
                                "removed": false,
                                "file": {
                                    "id": "f_new",
                                    "name": "NewMovie.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_disk"],
                                    "size": "1048576",
                                    "md5Checksum": "md5_new",
                                    "modifiedTime": "2026-01-02T00:00:00Z",
                                    "trashed": false
                                }
                            }
                        ]
                    }))
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_disk".into(),
            name: "DiskAcc".into(),
            email: "disk@example.com".into(),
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
        let drive = DriveRecord {
            drive_id: "drv_disk".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_disk".into(),
                parent_id: "drv_disk".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let task = SyncTask {
            id: "task_disk".into(),
            name: "DiskTask".into(),
            enabled: true,
            drive_id: "drv_disk".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv_disk".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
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
            cloud_base_url: "https://example.com".into(),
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
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 10,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // First attempt hits local delete + STRM write errors: cursor must stay at tok_1.
        let outcome1 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_disk",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome1.status, IncrementalSyncStatus::Deferred);
        assert_eq!(
            db.get_drive("drv_disk")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_1",
            "local disk error must hold start_page_token at base_token"
        );
        assert!(
            db.get_node("f_old").await.unwrap().is_some(),
            "deferred window must not delete gd_nodes"
        );
        assert!(
            db.get_node("f_new").await.unwrap().is_none(),
            "deferred window must not advance gd_nodes"
        );

        // Resolve disk obstructions: turn OldMovie.strm into a normal file and clear NewMovie.strm.
        std::fs::remove_dir(&blocked_create_strm).unwrap();
        std::fs::remove_dir(&blocked_delete_strm).unwrap();
        std::fs::write(&blocked_delete_strm, "old-link").unwrap();

        // Retry replays tok_1, completes both local delete and STRM create, and commits tok_2.
        let outcome2 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_disk",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(outcome2.status, IncrementalSyncStatus::Committed);
        assert_eq!(
            db.get_drive("drv_disk")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(!blocked_delete_strm.exists());
        assert!(blocked_create_strm.is_file());
        assert!(db.get_node("f_old").await.unwrap().is_none());
        assert!(db.get_node("f_new").await.unwrap().is_some());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_post_apply_deferral_persists_delete_events_and_suppresses_ghost_approvals() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_post_apply_defer.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        // Task 1: deletable OldMovie.strm (succeeds in post-apply -> delete_events) + directory
        // obstruction at NewMovie.strm (deferred STRM create fails in post-apply -> flips
        // defer_token_advance = true after Task 1 already deleted OldMovie.strm).
        let strm_dir_1 = tmp.path().join("strm_1");
        std::fs::create_dir_all(&strm_dir_1).unwrap();
        let old_strm_1 = strm_dir_1.join("OldMovie.strm");
        std::fs::write(&old_strm_1, "old-link").unwrap();
        let blocked_new_strm_1 = strm_dir_1.join("NewMovie.strm");
        std::fs::create_dir_all(&blocked_new_strm_1).unwrap();

        // Task 2: triggers delete circuit breaker in pre-commit; its PendingApprovalBatch is
        // discarded when Task 1 flips defer_token_advance = true post-apply.
        let strm_dir_2 = tmp.path().join("strm_2");
        std::fs::create_dir_all(&strm_dir_2).unwrap();
        let trigger_strm_2 = strm_dir_2.join("OldMovie.strm");
        std::fs::write(&trigger_strm_2, "old-link-2").unwrap();
        for i in 0..5 {
            std::fs::write(strm_dir_2.join(format!("Keep{}.strm", i)), "keep").unwrap();
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_pa", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(json!({
                        "newStartPageToken": "tok_2",
                        "changes": [
                            { "fileId": "f_old", "removed": true },
                            {
                                "fileId": "f_new",
                                "removed": false,
                                "file": {
                                    "id": "f_new",
                                    "name": "NewMovie.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_pa"],
                                    "size": "1048576",
                                    "md5Checksum": "md5_new",
                                    "modifiedTime": "2026-01-02T00:00:00Z",
                                    "trashed": false
                                }
                            }
                        ]
                    }))
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_pa".into(),
            name: "PaAcc".into(),
            email: "pa@example.com".into(),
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
        let drive = DriveRecord {
            drive_id: "drv_pa".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_pa".into(),
                parent_id: "drv_pa".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let make_task =
            |id: &str, name: &str, dir: &std::path::Path, cb: bool, max_del: usize| SyncTask {
                id: id.into(),
                name: name.into(),
                enabled: true,
                drive_id: "drv_pa".into(),
                cloud_monitor_path: "/Movies".into(),
                cloud_monitor_folder_id: "drv_pa".into(),
                local_mount_root: String::new(),
                strm_output_dir: dir.to_string_lossy().to_string(),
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
                cloud_base_url: "https://example.com".into(),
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
                direct_folder_delete_fastpath: true,
                circuit_breaker_enabled: cb,
                max_delete_count: max_del,
                max_delete_ratio: 0.99,
                last_run_at: None,
                last_status: String::new(),
            };
        let task1 = make_task("task_pa_1", "PaTask1", &strm_dir_1, false, 10);
        // Task 2 has only f_old deleted (no net create offset since NewMovie.strm is already on
        // disk), and max_delete_count = 0 so 1 net delete triggers the delete circuit breaker.
        std::fs::write(strm_dir_2.join("NewMovie.strm"), "existing").unwrap();
        let task2 = make_task("task_pa_2", "PaTask2", &strm_dir_2, true, 0);
        db.upsert_task(&task1).await.unwrap();
        db.upsert_task(&task2).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // Attempt 1: Task 1 deletes OldMovie.strm on disk then fails deferred create of NewMovie.strm
        // in post-apply, flipping defer_token_advance = true.
        let outcome1 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_pa",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome1.status, IncrementalSyncStatus::Deferred);
        assert_eq!(
            db.get_drive("drv_pa")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_1"
        );
        assert!(
            !old_strm_1.exists(),
            "Task 1 local delete executed on disk before post-apply error"
        );
        assert_eq!(
            coord.recent_task_delete_count("task_pa_1").await.unwrap(),
            1,
            "real disk delete must be persisted to task_delete_events even on post-apply deferral"
        );
        assert!(
            db.list_pending_approvals().await.unwrap().is_empty(),
            "deferred window must not persist pending_approvals"
        );
        for rep in &outcome1.reports {
            assert!(
                rep.pending_approval_id.is_none(),
                "deferred reports must not expose unpersisted pending_approval_id"
            );
        }
        let history1 = db.list_history(10).await.unwrap();
        assert!(
            history1
                .iter()
                .all(|(_, h)| h.pending_approval_id.is_none()),
            "sync_history must not record ghost pending_approval_id when deferred"
        );
        assert!(
            trigger_strm_2.exists(),
            "Task 2 circuit breaker protected Trigger STRM on disk"
        );

        // Clear the directory obstruction and retry: cursor commits, delete ledger is not
        // double-counted, and Task 2's approval batch is now persisted.
        std::fs::remove_dir(&blocked_new_strm_1).unwrap();
        let outcome2 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_pa",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(outcome2.status, IncrementalSyncStatus::Committed);
        assert_eq!(
            db.get_drive("drv_pa")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(blocked_new_strm_1.is_file());
        assert_eq!(
            coord.recent_task_delete_count("task_pa_1").await.unwrap(),
            1,
            "retry must not double-count already-deleted STRM in task_delete_events"
        );
        let approvals = db.list_pending_approvals().await.unwrap();
        assert_eq!(approvals.len(), 1);
        let task2_rep = outcome2
            .reports
            .iter()
            .find(|r| r.task_id == "task_pa_2")
            .unwrap();
        assert_eq!(
            task2_rep.pending_approval_id.as_deref(),
            Some(approvals[0].id.as_str())
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_post_apply_permanent_error_does_not_defer_cursor() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_perm_post_apply.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        let strm_dir = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let old_strm = strm_dir.join("OldMovie.strm");
        std::fs::write(&old_strm, "old-link").unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let long_name = format!("{}.mkv", "a".repeat(300));
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_perm", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let long_name = long_name.clone();
                    async move {
                        Json(json!({
                            "newStartPageToken": "tok_2",
                            "changes": [
                                { "fileId": "f_old", "removed": true },
                                {
                                    "fileId": "f_too_long",
                                    "removed": false,
                                    "file": {
                                        "id": "f_too_long",
                                        "name": long_name,
                                        "mimeType": "video/x-matroska",
                                        "parents": ["drv_perm"],
                                        "size": "1048576",
                                        "md5Checksum": "md5_long",
                                        "modifiedTime": "2026-01-02T00:00:00Z",
                                        "trashed": false
                                    }
                                }
                            ]
                        }))
                    }
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_perm".into(),
            name: "PermAcc".into(),
            email: "perm@example.com".into(),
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
        let drive = DriveRecord {
            drive_id: "drv_perm".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_perm".into(),
                parent_id: "drv_perm".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let task = SyncTask {
            id: "task_perm".into(),
            name: "PermTask".into(),
            enabled: true,
            drive_id: "drv_perm".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv_perm".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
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
            cloud_base_url: "https://example.com".into(),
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
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 10,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let outcome = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_perm",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(
            outcome.status,
            IncrementalSyncStatus::Committed,
            "permanent unsafe relative path error in deferred STRM create must not defer cursor"
        );
        assert_eq!(
            db.get_drive("drv_perm")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(!old_strm.exists());
        assert_eq!(outcome.reports.len(), 1);
        assert_eq!(outcome.reports[0].errors.len(), 1);

        coord.shutdown_log_writer().await;
    }
}
