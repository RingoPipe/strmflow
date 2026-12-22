use super::*;
use crate::db::Database;
use crate::gdrive::{DriveChangeEntry, GoogleDriveHub};
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::time::Instant;

impl SyncCoordinator {
    /// Caller MUST hold `self.lock_for_drive(ctx.drive_id)`.
    async fn reconcile_tree_rebuild_window_locked(
        &self,
        ctx: crate::engine::tree_pull::TreeWindowReconcileContext<'_>,
    ) -> anyhow::Result<(bool, Vec<crate::engine::incremental::PendingTaskDownstream>)> {
        let applied = if ctx.allow_window_commit {
            self.commit_deferred_window_changes_cas_locked(
                ctx.drive_id,
                ctx.drive_name,
                ctx.expected_token_before,
                ctx.deferred_window_changes,
                None,
            )
            .await?
        } else {
            false
        };

        let mut pending_downstream = Vec::new();
        let mut reconcile_all_ok = true;
        for t in ctx.healthy_tasks {
            match Box::pin(self.run_task_full_sync_body_locked(
                t.clone(),
                ctx.cfg.clone(),
                SyncTriggerMode::FullTree,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                None,
                None,
            ))
            .await
            {
                Ok((rep, pd)) => {
                    if let Some(pd) = pd {
                        pending_downstream.push(pd);
                    }
                    if rep.strm_created > 0
                        || rep.strm_deleted > 0
                        || rep.meta_downloaded > 0
                        || rep.meta_deleted_or_gc > 0
                    {
                        self.emit_log(
                            "SUCCESS",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                                rep.task_name,
                                rep.strm_created,
                                rep.strm_deleted,
                                rep.meta_downloaded,
                                rep.meta_deleted_or_gc
                            ),
                        );
                    }
                }
                Err(e) => {
                    reconcile_all_ok = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                    );
                }
            }
        }

        if ctx.allow_window_commit && applied {
            if let Some(wtok) = ctx.pending_window_token {
                if reconcile_all_ok {
                    let drive_id_owned = ctx.drive_id.to_string();
                    let wtok_owned = wtok.to_string();
                    self.db
                        .run_blocking_write(move |db| {
                            db.refresh_drive_stats_and_token(&drive_id_owned, &wtok_owned)
                        })
                        .await?;
                } else {
                    self.emit_log(
                        "WARN",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期部分任务对账失败，暂缓推进游标至 {}，待下轮增量自动补齐",
                            ctx.drive_name, wtok
                        ),
                    );
                }
            }
        }

        Ok((reconcile_all_ok, pending_downstream))
    }
}

#[test]
fn test_apply_window_changes_to_db_handles_create_rename_and_unresolved_delete() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "pilipili2".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.blocking().upsert_drive(&drive).unwrap();
    let initial_nodes = vec![
        CloudNode {
            id: "sb".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "_strmflow_e2e_test".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "ep_old".into(),
            drive_id: "drv1".into(),
            parent_id: "sb".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 100,
            md5_checksum: "m1".into(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.blocking()
        .replace_drive_tree(&drive, &initial_nodes)
        .unwrap();

    // Simulate window changes: child before new parent folder + rename + delete of already-vanished node
    let window_changes = vec![
        DriveChangeEntry {
            file_id: "new_ep".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "new_ep".into(),
                drive_id: "drv1".into(),
                parent_id: "new_dir".into(),
                name: "E13.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 200,
                md5_checksum: "m2".into(),
                modified_time: 2,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "new_dir".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "new_dir".into(),
                drive_id: "drv1".into(),
                parent_id: "sb".into(),
                name: "NewShow".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 2,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "ep_old".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "ep_old".into(),
                drive_id: "drv1".into(),
                parent_id: "sb".into(),
                name: "E01_2160p.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 100,
                md5_checksum: "m1".into(),
                modified_time: 3,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "vanished_before_list".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    let bdb = db.blocking();
    let (hints, paths, unresolved_del) = SyncCoordinator::apply_window_changes_to_db(
        &bdb,
        "drv1",
        window_changes,
        Some("tok_after_window"),
    )
    .unwrap();
    assert!(unresolved_del);
    assert_eq!(
        bdb.resolve_node_path("new_ep").unwrap().as_deref(),
        Some("/pilipili2/_strmflow_e2e_test/NewShow/E13.mkv")
    );
    assert_eq!(
        bdb.resolve_node_path("ep_old").unwrap().as_deref(),
        Some("/pilipili2/_strmflow_e2e_test/E01_2160p.mkv")
    );
    assert!(paths
        .iter()
        .any(|p| p == "/pilipili2/_strmflow_e2e_test/E01.mkv"));
    assert!(hints
        .iter()
        .any(|h| h.path == "/pilipili2/_strmflow_e2e_test/NewShow" && h.is_dir && !h.is_deleted));
}

#[test]
fn test_select_affected_tasks_for_window_changes_scopes_precisely() {
    let mk_task = |id: &str, cloud_path: &str| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: "drv1".into(),
        cloud_monitor_path: cloud_path.into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: "/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 10,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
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
    let tasks = vec![
        mk_task("anime", "/pilipili2/pilipili/动漫"),
        mk_task("sandbox", "/pilipili2/_strmflow_e2e_test"),
    ];

    let affected = SyncCoordinator::select_affected_tasks_for_window_changes(
        &tasks,
        "pilipili2",
        &["/pilipili2/_strmflow_e2e_test/Show/E01.mkv".to_string()],
        false,
    );
    assert_eq!(affected.len(), 1);
    assert_eq!(affected[0].id, "sandbox");

    let affected_all =
        SyncCoordinator::select_affected_tasks_for_window_changes(&tasks, "pilipili2", &[], true);
    assert_eq!(affected_all.len(), 2);
}

#[tokio::test]
async fn test_stage_window_changes_is_read_only_and_cas_prevents_backwards_token_overwrite() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_win".into(),
        drive_name: "WinDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let initial_nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_win".into(),
            parent_id: "drv_win".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_old".into(),
            drive_id: "drv_win".into(),
            parent_id: "dir_movies".into(),
            name: "Old.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1000,
            md5_checksum: "md5old".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

    let deferred = vec![
        DriveChangeEntry {
            file_id: "file_new".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_new".into(),
                drive_id: "drv_win".into(),
                parent_id: "dir_movies".into(),
                name: "New.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2000,
                md5_checksum: "md5new".into(),
                modified_time: 2000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "file_old".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    // 1. Read-only staging must compute hints/paths WITHOUT mutating `gd_nodes` or `start_page_token`
    let (_overlay, hints, changed_paths, unresolved_del) =
        SyncCoordinator::stage_window_changes(&db.blocking(), deferred.clone()).unwrap();
    assert!(!unresolved_del);
    assert_eq!(hints.len(), 2);
    assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/New.mkv")));
    assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/Old.mkv")));
    assert!(db.get_node("file_new").await.unwrap().is_none());
    assert!(db.get_node("file_old").await.unwrap().is_some());
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // 2. If a concurrent incremental sync advanced cursor to `tok_200` during the unlocked gap,
    //    CAS commit must refuse to overwrite `start_page_token` backwards to `tok_150` or re-apply stale changes.
    db.refresh_drive_stats_and_token("drv_win", "tok_200")
        .await
        .unwrap();
    let applied_when_advanced = coord
        .commit_deferred_window_changes_cas_locked(
            "drv_win",
            "WinDrive",
            "tok_100",
            deferred.clone(),
            Some("tok_150"),
        )
        .await
        .unwrap();
    assert!(!applied_when_advanced);
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200"
    );
    assert!(db.get_node("file_new").await.unwrap().is_none());

    // 3. When cursor still matches `token_before`, CAS commit atomically applies `gd_nodes` + `tok_150`.
    db.refresh_drive_stats_and_token("drv_win", "tok_100")
        .await
        .unwrap();
    let applied_when_matching = coord
        .commit_deferred_window_changes_cas_locked(
            "drv_win",
            "WinDrive",
            "tok_100",
            deferred,
            Some("tok_150"),
        )
        .await
        .unwrap();
    assert!(applied_when_matching);
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_150"
    );
    assert!(db.get_node("file_new").await.unwrap().is_some());
    assert!(db.get_node("file_old").await.unwrap().is_none());
}

#[tokio::test]
async fn test_tree_rebuild_reconciles_healthy_tasks_even_when_cursor_already_advanced() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    // Pre-existing stale STRM on disk that must be cleaned up by TreeRebuildReconcile.
    let old_strm = strm_dir.join("Old.strm");
    std::fs::write(&old_strm, "/mount/Movies/Old.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let cfg = AppConfig::default();
    db.save_config(&cfg).await.unwrap();
    db.upsert_account(&GoogleAccount {
        id: "acc1".into(),
        name: "TestAcc".into(),
        email: "test@local".into(),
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

    // Phase 2 replaced `gd_nodes` with the mid-flight listing (New.mkv present, Old.mkv gone),
    // and a concurrent incremental sync already advanced `start_page_token` from `tok_100` to `tok_200`.
    let drive = DriveRecord {
        drive_id: "drv_rec_adv".into(),
        drive_name: "RecAdvDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_200".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 2,
    };
    let nodes = vec![
        CloudNode {
            id: "drv_rec_adv".into(),
            drive_id: "drv_rec_adv".into(),
            parent_id: String::new(),
            name: "RecAdvDrive".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_rec_adv".into(),
            parent_id: "drv_rec_adv".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_new".into(),
            drive_id: "drv_rec_adv".into(),
            parent_id: "dir_movies".into(),
            name: "New.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 2048,
            md5_checksum: "md5new".into(),
            modified_time: 2000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let task = SyncTask {
        id: "task_rec_adv".into(),
        name: "RecAdvTask".into(),
        enabled: true,
        drive_id: "drv_rec_adv".into(),
        cloud_monitor_path: "/RecAdvDrive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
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
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let lock = coord.lock_for_drive("drv_rec_adv");
    let _guard = lock.lock().await;
    let (all_ok, _) = coord
        .reconcile_tree_rebuild_window_locked(
            crate::engine::tree_pull::TreeWindowReconcileContext {
                drive_id: "drv_rec_adv",
                drive_name: "RecAdvDrive",
                expected_token_before: "tok_100",
                deferred_window_changes: vec![DriveChangeEntry {
                    file_id: "file_stale".into(),
                    removed_or_trashed: false,
                    node: Some(CloudNode {
                        id: "file_stale".into(),
                        drive_id: "drv_rec_adv".into(),
                        parent_id: "dir_movies".into(),
                        name: "Stale.mkv".into(),
                        mime_type: "video/x-matroska".into(),
                        is_dir: false,
                        size: 1024,
                        md5_checksum: "md5stale".into(),
                        modified_time: 1500,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                        trashed: false,
                    }),
                }],
                pending_window_token: Some("tok_150"),
                healthy_tasks: vec![task],
                cfg: &cfg,
                allow_window_commit: true,
                parent_ctrl: None,
            },
        )
        .await
        .unwrap();
    assert!(all_ok);

    // Cursor must NOT be overwritten backwards from `tok_200` to `tok_150`, and stale deferred
    // window changes must NOT be re-applied.
    assert_eq!(
        db.get_drive("drv_rec_adv")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200"
    );
    assert!(db.get_node("file_stale").await.unwrap().is_none());

    // Crucially, `healthy_tasks` MUST still have been reconciled against `gd_nodes`:
    // `New.strm` created and orphaned `Old.strm` removed.
    assert!(
        strm_dir.join("New.strm").exists(),
        "New.strm must be created even when CAS returned applied=false"
    );
    assert!(
        !old_strm.exists(),
        "orphaned Old.strm must be deleted even when CAS returned applied=false"
    );
}

#[tokio::test]
async fn test_tree_rebuild_does_not_advance_token_when_task_reconcile_fails() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let mount_dir = tmp_dir.join("mount");
    let valid_strm_dir = tmp_dir.join("strm_ok");
    // A regular file path used as `strm_output_dir` causes `run_task_full_sync_body_locked`
    // to fail when creating the output directory.
    let blocking_file = tmp_dir.join("not_a_dir");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&valid_strm_dir).unwrap();
    std::fs::write(&blocking_file, "blocker").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let cfg = AppConfig::default();
    db.save_config(&cfg).await.unwrap();
    db.upsert_account(&GoogleAccount {
        id: "acc1".into(),
        name: "TestAcc".into(),
        email: "test@local".into(),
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

    let drive = DriveRecord {
        drive_id: "drv_rec_fail".into(),
        drive_name: "RecFailDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 2,
    };
    let initial_nodes = vec![
        CloudNode {
            id: "drv_rec_fail".into(),
            drive_id: "drv_rec_fail".into(),
            parent_id: String::new(),
            name: "RecFailDrive".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_rec_fail".into(),
            parent_id: "drv_rec_fail".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_old".into(),
            drive_id: "drv_rec_fail".into(),
            parent_id: "dir_movies".into(),
            name: "Old.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5old".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

    let mk_task = |id: &str, out_dir: &std::path::Path| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: "drv_rec_fail".into(),
        cloud_monitor_path: "/RecFailDrive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: out_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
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
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };

    let failing_task = mk_task("task_fail", &blocking_file);
    let ok_task = mk_task("task_ok", &valid_strm_dir);
    db.upsert_task(&failing_task).await.unwrap();
    db.upsert_task(&ok_task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let deferred = vec![
        DriveChangeEntry {
            file_id: "file_new".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_new".into(),
                drive_id: "drv_rec_fail".into(),
                parent_id: "dir_movies".into(),
                name: "New.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2048,
                md5_checksum: "md5new".into(),
                modified_time: 2000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "file_old".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    // 1. When a healthy task fails inside `run_task_full_sync_body_locked`, deferred window
    //    changes are applied to `gd_nodes` with `token_to_commit = None`, and `start_page_token`
    //    must NOT advance to `tok_150`.
    let lock = coord.lock_for_drive("drv_rec_fail");
    let _guard = lock.lock().await;
    let (all_ok_fail, _) = coord
        .reconcile_tree_rebuild_window_locked(
            crate::engine::tree_pull::TreeWindowReconcileContext {
                drive_id: "drv_rec_fail",
                drive_name: "RecFailDrive",
                expected_token_before: "tok_100",
                deferred_window_changes: deferred,
                pending_window_token: Some("tok_150"),
                healthy_tasks: vec![failing_task],
                cfg: &cfg,
                allow_window_commit: true,
                parent_ctrl: None,
            },
        )
        .await
        .unwrap();
    assert!(!all_ok_fail);
    assert!(db.get_node("file_new").await.unwrap().is_some());
    assert!(db.get_node("file_old").await.unwrap().is_none());
    assert_eq!(
        db.get_drive("drv_rec_fail")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100",
        "start_page_token must NOT advance when any healthy task fails reconciliation"
    );

    // 2. When all healthy tasks succeed, `start_page_token` advances to `tok_150`.
    let (all_ok_pass, _) = coord
        .reconcile_tree_rebuild_window_locked(
            crate::engine::tree_pull::TreeWindowReconcileContext {
                drive_id: "drv_rec_fail",
                drive_name: "RecFailDrive",
                expected_token_before: "tok_100",
                deferred_window_changes: Vec::new(),
                pending_window_token: Some("tok_150"),
                healthy_tasks: vec![ok_task],
                cfg: &cfg,
                allow_window_commit: true,
                parent_ctrl: None,
            },
        )
        .await
        .unwrap();
    assert!(all_ok_pass);
    assert!(valid_strm_dir.join("New.strm").exists());
    assert_eq!(
        db.get_drive("drv_rec_fail")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_150",
        "start_page_token must advance to pending_window_token once all healthy tasks succeed"
    );
}

#[tokio::test]
async fn test_resolve_drive_read_pool_uses_o1_sqlite_queries_and_preserves_order() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("pool.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 100.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut pool_ids = Vec::new();
    for i in 0..20 {
        let acc = make_test_sa_account(
            &format!("sa_{:02}", i),
            &format!("proj_{}", i % 4),
            i != 3 && i != 11,
        );
        db.upsert_account(&acc).await.unwrap();
        pool_ids.push(acc.id);
    }
    // Include a duplicate entry to verify deduplication preserves first-seen order.
    pool_ids.push("sa_00".to_string());

    let pool = AccountPool {
        id: "pool_20".into(),
        name: "Pool 20".into(),
        description: String::new(),
        account_ids: pool_ids,
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 12,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let primary = make_test_sa_account("sa_primary", "proj_0", true);
    let drive = DriveRecord {
        drive_id: "drv_pool_20".into(),
        account_id: primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };

    db.reset_query_stats();
    let (resolved, pkey, strat, conc, cd) = coord.resolve_drive_read_pool(&drive, &primary).await;
    assert_eq!(pkey, "pool_20");
    assert_eq!(strat, PoolScheduleStrategy::RoundRobin);
    assert_eq!(conc, 12);
    assert_eq!(cd, 15);
    assert_eq!(resolved.len(), 18, "2 disabled accounts must be excluded");
    let resolved_ids: Vec<&str> = resolved.iter().map(|a| a.id.as_str()).collect();
    let expected_ids: Vec<String> = (0..20)
        .filter(|&i| i != 3 && i != 11)
        .map(|i| format!("sa_{:02}", i))
        .collect();
    let expected_refs: Vec<&str> = expected_ids.iter().map(|s| s.as_str()).collect();
    assert_eq!(resolved_ids, expected_refs);

    let qstats = db.query_stats();
    assert_eq!(qstats.get_pool_calls, 1);
    assert_eq!(
        qstats.get_accounts_by_ids_calls, 1,
        "resolve_drive_read_pool must load all pool accounts in O(1) SQLite queries"
    );
    assert_eq!(
        qstats.get_account_calls, 0,
        "resolve_drive_read_pool must not loop per-account db.get_account()"
    );
    assert_eq!(qstats.get_drive_calls, 0);
    assert_eq!(qstats.list_drives_calls, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_commit_tree_pull_window_cas_prevents_regression_and_commits_on_match() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_pull_cas".into(),
        account_id: "acc_pull_cas".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "PullCasDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_200".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let root_dir = CloudNode {
        id: "dir_movies".into(),
        drive_id: "drv_pull_cas".into(),
        parent_id: "drv_pull_cas".into(),
        name: "Movies".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &[root_dir]).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let window_change = DriveChangeEntry {
        file_id: "file_win_1".into(),
        removed_or_trashed: false,
        node: Some(CloudNode {
            id: "file_win_1".into(),
            drive_id: "drv_pull_cas".into(),
            parent_id: "dir_movies".into(),
            name: "Window.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5win".into(),
            modified_time: 1500,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }),
    };

    let lock = coord.lock_for_drive("drv_pull_cas");
    let _guard = lock.lock().await;

    // 1. Mismatch: DB cursor already advanced to `tok_200` during unlocked Phase 2b.
    //    Committing a stale window from `tok_100 -> tok_150` must be skipped without regressing token.
    let skipped = coord
        .commit_tree_pull_window_locked(
            drive.clone(),
            Instant::now(),
            "tok_100".into(),
            false,
            Ok(("tok_150".into(), vec![window_change.clone()])),
        )
        .await
        .unwrap();
    assert_eq!(skipped.window_change_count, 0);
    assert_eq!(skipped.drive.start_page_token, "tok_200");
    assert!(db.get_node("file_win_1").await.unwrap().is_none());

    // 2. Match: DB cursor matches `tok_200`, so window change is committed and token advances to `tok_250`.
    let committed = coord
        .commit_tree_pull_window_locked(
            drive,
            Instant::now(),
            "tok_200".into(),
            false,
            Ok(("tok_250".into(), vec![window_change])),
        )
        .await
        .unwrap();
    assert_eq!(committed.window_change_count, 1);
    assert_eq!(committed.drive.start_page_token, "tok_250");
    assert!(db.get_node("file_win_1").await.unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_reconcile_tree_rebuild_window_no_split_brain_on_failure_and_atomic_commit_on_success()
{
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let mount_dir = tmp_dir.join("mount");
    let valid_strm_dir = tmp_dir.join("strm_ok");
    let blocking_file = tmp_dir.join("not_a_dir");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&valid_strm_dir).unwrap();
    std::fs::write(&blocking_file, "blocker").unwrap();
    std::fs::write(valid_strm_dir.join("Old.strm"), "/mount/Movies/Old.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let cfg = AppConfig::default();
    db.save_config(&cfg).await.unwrap();
    db.upsert_account(&make_test_sa_account("acc_nosb", "proj-nosb", true))
        .await
        .unwrap();

    let drive = DriveRecord {
        drive_id: "drv_nosb".into(),
        drive_name: "NoSbDrive".into(),
        account_id: "acc_nosb".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 3,
    };
    let initial_nodes = vec![
        CloudNode {
            id: "drv_nosb".into(),
            drive_id: "drv_nosb".into(),
            parent_id: String::new(),
            name: "NoSbDrive".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_nosb".into(),
            parent_id: "drv_nosb".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_old".into(),
            drive_id: "drv_nosb".into(),
            parent_id: "dir_movies".into(),
            name: "Old.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5old".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

    let mk_task = |id: &str, out_dir: &std::path::Path| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: "drv_nosb".into(),
        cloud_monitor_path: "/NoSbDrive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: out_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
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
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };

    let failing_task = mk_task("task_nosb_fail", &blocking_file);
    let ok_task = mk_task("task_nosb_ok", &valid_strm_dir);
    db.upsert_task(&failing_task).await.unwrap();
    db.upsert_task(&ok_task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let deferred = vec![
        DriveChangeEntry {
            file_id: "file_new".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_new".into(),
                drive_id: "drv_nosb".into(),
                parent_id: "dir_movies".into(),
                name: "New.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2048,
                md5_checksum: "md5new".into(),
                modified_time: 2000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "file_old".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    // 1. Failing task: neither `gd_nodes` nor `start_page_token` is mutated (ZERO SQLite split-brain).
    let (all_ok_fail, _) = coord
        .reconcile_tree_rebuild_window(crate::engine::tree_pull::TreeWindowReconcileContext {
            drive_id: "drv_nosb",
            drive_name: "NoSbDrive",
            expected_token_before: "tok_100",
            deferred_window_changes: deferred.clone(),
            pending_window_token: Some("tok_150"),
            healthy_tasks: vec![failing_task],
            cfg: &cfg,
            allow_window_commit: true,
            parent_ctrl: None,
        })
        .await
        .unwrap();
    assert!(!all_ok_fail);
    assert!(
        db.get_node("file_new").await.unwrap().is_none(),
        "gd_nodes must NOT be mutated to T_win while start_page_token stays at T_0"
    );
    assert!(
        db.get_node("file_old").await.unwrap().is_some(),
        "gd_nodes must remain consistent at T_0 when reconcile fails"
    );
    assert_eq!(
        db.get_drive("drv_nosb")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    // 2. Healthy task: reconciles local disk against in-memory overlay, then atomically commits
    //    BOTH `gd_nodes` AND `start_page_token = tok_150` together.
    let (all_ok_pass, _) = coord
        .reconcile_tree_rebuild_window(crate::engine::tree_pull::TreeWindowReconcileContext {
            drive_id: "drv_nosb",
            drive_name: "NoSbDrive",
            expected_token_before: "tok_100",
            deferred_window_changes: deferred,
            pending_window_token: Some("tok_150"),
            healthy_tasks: vec![ok_task],
            cfg: &cfg,
            allow_window_commit: true,
            parent_ctrl: None,
        })
        .await
        .unwrap();
    assert!(all_ok_pass);
    assert!(valid_strm_dir.join("New.strm").exists());
    assert!(!valid_strm_dir.join("Old.strm").exists());
    assert!(db.get_node("file_new").await.unwrap().is_some());
    assert!(db.get_node("file_old").await.unwrap().is_none());
    assert_eq!(
        db.get_drive("drv_nosb")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_150"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_pull_drive_full_tree_two_phase_concurrent_sync_applies_window_atomically_or_aborts() {
    use axum::{routing::get, routing::post, Json, Router};

    async fn run_scenario(fail_phase_1b: bool) {
        let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
        let tmp_dir = _tmp_dir_guard.path().to_path_buf();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let drive_id = if fail_phase_1b {
            "drv_conc_err"
        } else {
            "drv_conc_ok"
        };
        let acc = make_test_sa_account_with_token_uri("sa_conc_pull", String::new());
        db.upsert_account(&acc).await.unwrap();
        let initial_drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "ConcDrive".into(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&initial_drive).await.unwrap();
        db.replace_drive_tree(
            &initial_drive,
            &[
                CloudNode {
                    id: drive_id.into(),
                    drive_id: drive_id.into(),
                    parent_id: String::new(),
                    name: "ConcDrive".into(),
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                },
                CloudNode {
                    id: "existing_file".into(),
                    drive_id: drive_id.into(),
                    parent_id: drive_id.into(),
                    name: "Old.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 2048,
                    md5_checksum: "md5old".into(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                },
            ],
        )
        .await
        .unwrap();

        let db_for_files = db.clone();
        let drive_id_owned = drive_id.to_string();
        let drive_id_changes = drive_id.to_string();
        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "mock_access_token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_100" })) }),
            )
            .route(
                "/files",
                get(move || {
                    let db_c = db_for_files.clone();
                    let did = drive_id_owned.clone();
                    async move {
                        // Simulate a concurrent incremental sync advancing `start_page_token`
                        // from `tok_100` -> `tok_150` and inserting `concurrent_file` during Phase 1a!
                        db_c.upsert_node(&CloudNode {
                            id: "concurrent_file".into(),
                            drive_id: did.clone(),
                            parent_id: did.clone(),
                            name: "Concurrent.mkv".into(),
                            mime_type: "video/x-matroska".into(),
                            is_dir: false,
                            size: 4096,
                            md5_checksum: "md5conc".into(),
                            modified_time: 0,
                            trashed: false,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                        })
                        .await
                        .unwrap();
                        db_c.refresh_drive_stats_and_token(&did, "tok_150")
                            .await
                            .unwrap();
                        // Full-tree listing reflects snapshot @ tok_100 (lacks `concurrent_file`).
                        Json(serde_json::json!({
                            "files": [{
                                "id": "listed_file",
                                "name": "Listed.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": [did],
                                "size": "1024",
                                "md5Checksum": "md5listed",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }]
                        }))
                    }
                }),
            )
            .route(
                "/changes",
                get(move || {
                    let did = drive_id_changes.clone();
                    async move {
                        if fail_phase_1b {
                            return (
                                axum::http::StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({ "error": "simulated phase 1b failure" })),
                            );
                        }
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "newStartPageToken": "tok_160",
                                "changes": [{
                                    "fileId": "concurrent_file",
                                    "removed": false,
                                    "file": {
                                        "id": "concurrent_file",
                                        "name": "Concurrent.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": [did],
                                        "size": "4096",
                                        "md5Checksum": "md5conc",
                                        "modifiedTime": "2026-01-01T00:01:00Z",
                                        "trashed": false
                                    }
                                }]
                            })),
                        )
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 50.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        coord
            .gdrive
            .set_test_token_uri_override(format!("{}/token", base_url));
        coord.gdrive.set_test_drive_api_base(base_url);

        let res = coord
            .pull_drive_full_tree_two_phase_with_control(
                drive_id, None, false, true, // defer_window_token = true
                false, None,
            )
            .await;
        srv.abort();

        if fail_phase_1b {
            assert!(
                res.is_err(),
                "pull must abort when concurrent sync advanced token and Phase 1b failed"
            );
            let drv = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(
                drv.start_page_token, "tok_150",
                "cursor must remain at concurrent sync token tok_150"
            );
            assert!(
                db.get_node("concurrent_file").await.unwrap().is_some(),
                "concurrent_file must NOT be clobbered when Phase 1b fails"
            );
            assert!(
                db.get_node("existing_file").await.unwrap().is_some(),
                "existing gd_nodes must remain untouched on abort"
            );
        } else {
            let outcome = res
                .expect("pull must succeed when Phase 1b covers [tok_100 -> tok_160]")
                .expect("pull must return Some(outcome)");
            assert!(outcome.needs_reconcile);
            assert!(outcome.has_unresolved_delete);
            assert!(
                outcome.deferred_window_changes.is_empty(),
                "window changes must be atomically applied under drive_locks (not deferred) when concurrent sync ran"
            );
            assert!(outcome.pending_window_token.is_none());
            let drv = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(drv.start_page_token, "tok_160");
            assert!(
                db.get_node("concurrent_file").await.unwrap().is_some(),
                "concurrent_file must be present in gd_nodes immediately after Phase 2"
            );
            assert!(
                db.get_node("listed_file").await.unwrap().is_some(),
                "listed_file from Phase 1a must be present in gd_nodes"
            );
        }
    }

    run_scenario(false).await;
    run_scenario(true).await;
}

#[tokio::test]
async fn test_spawn_pull_drive_full_tree_cancels_maint_lock_wait_and_rclone_sleep() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use std::sync::Arc;
    use std::time::Duration;

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tp".into(),
        name: "TestAcc".into(),
        email: "tp@test.local".into(),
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

    let drive_id = "drv_tp_cancel";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "CancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let rclone_hit = Arc::new(tokio::sync::Notify::new());
    let rclone_hit_srv = Arc::clone(&rclone_hit);
    let rclone_app = Router::new().route(
        "/vfs/refresh",
        post(move || {
            let n = Arc::clone(&rclone_hit_srv);
            async move {
                n.notify_one();
                Json(serde_json::json!({ "result": { "": "OK" } }))
            }
        }),
    );
    let rc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rc_addr = rc_listener.local_addr().unwrap();
    let rc_srv = tokio::spawn(async move {
        let _ = axum::serve(rc_listener, rclone_app).await;
    });

    let drive_app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "mock_access_token",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_2" })) }),
        )
        .route(
            "/files",
            get(move || async move {
                Json(serde_json::json!({
                    "files": [{
                        "id": "f1",
                        "name": "Movie.mkv",
                        "mimeType": "video/x-matroska",
                        "parents": [drive_id],
                        "size": "1048576",
                        "md5Checksum": "m1",
                        "modifiedTime": "2026-01-01T00:00:00Z",
                        "trashed": false
                    }]
                }))
            }),
        )
        .route(
            "/changes",
            get(move || async move {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_3",
                    "changes": [{
                        "fileId": "f2",
                        "removed": false,
                        "file": {
                            "id": "f2",
                            "name": "WindowAdd.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": [drive_id],
                            "size": "2097152",
                            "md5Checksum": "m2",
                            "modifiedTime": "2026-01-01T00:01:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        );
    let gd_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gd_addr = gd_listener.local_addr().unwrap();
    let gd_base = format!("http://{}", gd_addr);
    let gd_srv = tokio::spawn(async move {
        let _ = axum::serve(gd_listener, drive_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 30;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".into(),
        name: "MockRclone".into(),
        enabled: true,
        host: format!("http://{}", rc_addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let task = SyncTask {
        id: "task_tp_cancel".into(),
        name: "TaskTpCancel".into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: "/CancelDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 1,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::LocalMount,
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
        circuit_breaker_enabled: false,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 50.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", gd_base));
    coord.gdrive.set_test_drive_api_base(gd_base);

    // Hold drive_maintenance_locks and verify cancelling spawned tree_pull unblocks immediately.
    let maint_guard = coord
        .maintenance_lock_for_drive(drive_id)
        .lock_owned()
        .await;
    assert!(coord.spawn_pull_drive_full_tree(drive_id).await.unwrap());
    assert!(
        !coord.spawn_pull_drive_full_tree(drive_id).await.unwrap(),
        "duplicate spawn_pull_drive_full_tree must return Ok(false)"
    );
    let job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "tree_pull" && j.target_id == drive_id)
        .expect("spawned tree_pull job must be active")
        .id;
    let cancel_t0 = Instant::now();
    coord.cancel_job(&job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "cancelled tree_pull waiting on maintenance lock must drain promptly"
    );
    assert!(
        cancel_t0.elapsed() < Duration::from_secs(2),
        "maintenance lock cancellation took {:?}",
        cancel_t0.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());
    drop(maint_guard);

    // Allow tree pull to reach the 30s rclone_wait_seconds sleep and cancel it promptly.
    let mut log_rx = coord.log_tx.subscribe();
    assert!(coord.spawn_pull_drive_full_tree(drive_id).await.unwrap());
    tokio::time::timeout(Duration::from_secs(3), rclone_hit.notified())
        .await
        .expect("tree pull should reach rclone notify before sleep");
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match log_rx.recv().await {
                Ok(ev) if ev.scope == "Rclone" => break,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    panic!("log channel closed before Rclone barrier log was emitted")
                }
            }
        }
    })
    .await
    .expect("tree pull should emit Rclone log immediately before sleep_cancellable");
    let sleep_job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "tree_pull" && j.target_id == drive_id)
        .expect("tree_pull job should still be active during rclone_wait_seconds sleep")
        .id;
    let sleep_cancel_t0 = Instant::now();
    coord.cancel_job(&sleep_job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "cancelled tree_pull during rclone_wait_seconds must drain promptly"
    );
    assert!(
        sleep_cancel_t0.elapsed() < Duration::from_secs(2),
        "rclone_wait_seconds sleep cancellation must complete well before 30s delay, took {:?}",
        sleep_cancel_t0.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());

    rc_srv.abort();
    gd_srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_commit_tree_pull_window_defers_empty_change_token_and_gates_on_retryable_errors() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp_dir = std::env::temp_dir().join(format!(
        "sf_tp_empty_defer_err_gate_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_tp_gate".into(),
        name: "AccTpGate".into(),
        email: "tpgate@test.local".into(),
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

    let drive_id = "drv_tp_gate";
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
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let nodes = vec![
        CloudNode {
            id: "show_1".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "Show1".into(),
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
            id: "meta_1".into(),
            drive_id: drive_id.into(),
            parent_id: "show_1".into(),
            name: "poster.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 16,
            md5_checksum: "md5_p1".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_tp_gate".into();
    task.name = "TaskTpGate".into();
    task.download_missing_meta = true;
    db.upsert_task(&task).await.unwrap();

    let fail_dl = Arc::new(AtomicBool::new(true));
    let fail_dl_srv = fail_dl.clone();
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_tp_gate",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/files/:id",
            get(move || {
                let fail = fail_dl_srv.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "simulated dl fail".to_string(),
                        )
                    } else {
                        (axum::http::StatusCode::OK, "<nfo>ok</nfo>".to_string())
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

    // Empty-change window token bump with `defer_window_token = true` must defer commit.
    let outcome = {
        let lock = coord.lock_for_drive(drive_id);
        let _guard = lock.lock().await;
        coord
            .commit_tree_pull_window_locked(
                drive.clone(),
                Instant::now(),
                "tok_100".into(),
                true,
                Ok(("tok_200".into(), Vec::new())),
            )
            .await
            .unwrap()
    };
    assert_eq!(outcome.pending_window_token.as_deref(), Some("tok_200"));
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100",
        "empty-change window token must stay deferred until reconciliation succeeds"
    );

    let cfg = db.load_config().unwrap();
    let (ok_fail, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            outcome.pending_window_token.as_deref(),
            vec![task.clone()],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    assert!(!ok_fail);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100",
        "retryable task errors during TreeRebuildReconcile must block pending_window_token commit"
    );

    fail_dl.store(false, Ordering::SeqCst);
    let (ok_pass, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            outcome.pending_window_token.as_deref(),
            vec![task],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    srv.abort();

    assert!(ok_pass);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200",
        "pending_window_token must commit once reconciliation finishes with zero retryable errors"
    );
    assert!(strm_dir.join("Show1").join("poster.nfo").exists());

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_tree_rebuild_reconcile_permanent_error_commits_and_retryable_hits_deferral_cap() {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_tp_perm_and_cap_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_tp_cap".into(),
        name: "AccTpCap".into(),
        email: "tpcap@test.local".into(),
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

    let drive_id = "drv_tp_cap";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "TpCapDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "show_1".into(),
                drive_id: drive_id.into(),
                parent_id: drive_id.into(),
                name: "Show1".into(),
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
                id: "nfo_1".into(),
                drive_id: drive_id.into(),
                parent_id: "show_1".into(),
                name: "poster.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_nfo".into(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_tp_cap".into();
    task.name = "TaskTpCap".into();
    task.cloud_monitor_path = "/TpCapDrive".into();
    task.download_missing_meta = true;
    db.upsert_task(&task).await.unwrap();

    // mode 0 = HTTP 403 fileNotDownloadable (permanent), mode 1 = HTTP 500 (retryable).
    let mode = Arc::new(AtomicU8::new(0));
    let mode_srv = mode.clone();
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_tp_cap",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(move || {
                let m = mode_srv.clone();
                async move {
                    if m.load(Ordering::SeqCst) == 0 {
                        (
                            StatusCode::FORBIDDEN,
                            r#"{"error":{"code":403,"message":"fileNotDownloadable"}}"#,
                        )
                    } else {
                        (StatusCode::INTERNAL_SERVER_ERROR, "simulated 500")
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());
    let cfg = db.load_config().unwrap();

    // Permanent HTTP 403 fileNotDownloadable must NOT block pending_window_token commit.
    let (ok_perm, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_100",
            Vec::new(),
            Some("tok_200"),
            vec![task.clone()],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    assert!(ok_perm);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200",
        "permanent HTTP 403 error during TreeRebuildReconcile must not stall pending_window_token"
    );

    // Retryable HTTP 500 defers up to MAX_CONSECUTIVE_TOKEN_DEFERRALS, then force-commits.
    mode.store(1, Ordering::SeqCst);
    for attempt in 1..=crate::engine::MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let (ok, _) = coord
            .reconcile_tree_rebuild_window_with_control(
                drive_id,
                &drive.drive_name,
                "tok_200",
                Vec::new(),
                Some("tok_300"),
                vec![task.clone()],
                &cfg,
                true,
                None,
            )
            .await
            .unwrap();
        assert!(!ok);
        assert_eq!(
            db.get_drive(drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_200",
            "attempt {} should still defer pending_window_token",
            attempt
        );
    }

    let (ok_cap, _) = coord
        .reconcile_tree_rebuild_window_with_control(
            drive_id,
            &drive.drive_name,
            "tok_200",
            Vec::new(),
            Some("tok_300"),
            vec![task],
            &cfg,
            true,
            None,
        )
        .await
        .unwrap();
    srv.abort();

    assert!(!ok_cap);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_300",
        "reaching deferral cap during TreeRebuildReconcile must force-commit pending_window_token"
    );
    let has_cap_error = coord
        .log_ring
        .lock()
        .iter()
        .any(|ev| ev.level == "ERROR" && ev.message.contains("达到暂缓上限"));
    assert!(
        has_cap_error,
        "TreeRebuildReconcile force-commit at deferral cap must emit an ERROR log"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
