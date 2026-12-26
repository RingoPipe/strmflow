use super::super::*;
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

    // replaced `gd_nodes` with the mid-flight listing (New.mkv present, Old.mkv gone),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // When a healthy task fails inside `run_task_full_sync_body_locked`, deferred window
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

    // When all healthy tasks succeed, `start_page_token` advances to `tok_150`.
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // Mismatch: DB cursor already advanced to `tok_200` during unlocked Phase 2b.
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

    // Match: DB cursor matches `tok_200`, so window change is committed and token advances to `tok_250`.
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // Failing task: neither `gd_nodes` nor `start_page_token` is mutated (ZERO SQLite split-brain).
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

    // Healthy task: reconciles local disk against in-memory overlay, then atomically commits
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

#[tokio::test]
async fn test_commit_tree_pull_window_handles_fetch_error_and_empty_non_deferred_token_bump() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("win_err_empty.db")).unwrap();
    let drive = DriveRecord {
        drive_id: "drv_win_edge".into(),
        drive_name: "WinEdgeDrive".into(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let lock = coord.lock_for_drive("drv_win_edge");
    let _guard = lock.lock().await;

    // Non-fatal window fetch error logs WARN and preserves start_page_token.
    let err_outcome = coord
        .commit_tree_pull_window_locked(
            drive.clone(),
            Instant::now(),
            "tok_100".into(),
            false,
            Err(anyhow::anyhow!("transient network failure")),
        )
        .await
        .unwrap();
    assert_eq!(err_outcome.window_change_count, 0);
    assert_eq!(err_outcome.drive.start_page_token, "tok_100");
    assert!(coord
        .get_buffered_logs()
        .iter()
        .any(|ev| ev.level == "WARN" && ev.scope == "TreeSync"));

    // Empty change list with defer_window_token = false advances start_page_token directly.
    let bump_outcome = coord
        .commit_tree_pull_window_locked(
            drive,
            Instant::now(),
            "tok_100".into(),
            false,
            Ok(("tok_200".into(), Vec::new())),
        )
        .await
        .unwrap();
    assert_eq!(bump_outcome.window_change_count, 0);
    assert!(bump_outcome.pending_window_token.is_none());
    assert_eq!(bump_outcome.drive.start_page_token, "tok_200");

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reconcile_tasks_after_tree_rebuild_empty_tasks_mount_failures_and_cancel() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let allowed_dir = tmp_dir.path().join("allowed");
    let mount_dir = allowed_dir.join("mount");
    let strm_ok_dir = allowed_dir.join("strm_ok");
    let strm_bad_dir = allowed_dir.join("strm_bad");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_ok_dir).unwrap();
    std::fs::create_dir_all(&strm_bad_dir).unwrap();

    let ok_sign = allowed_dir.join(".ok_sign");
    let missing_sign = allowed_dir.join(".missing_sign");
    std::fs::write(&ok_sign, "ok").unwrap();

    let data_dir = tmp_dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("reconcile_edge.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.mount_checks = vec![
        CloudStatusRule {
            id: "mc-ok".into(),
            name: "OkMount".into(),
            enabled: true,
            sign_file: ok_sign.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        },
        CloudStatusRule {
            id: "mc-bad".into(),
            name: "BadMount".into(),
            enabled: true,
            sign_file: missing_sign.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        },
    ];
    db.save_config(&cfg).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_rec_edge".into(),
        drive_name: "RecEdgeDrive".into(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let nodes = vec![
        CloudNode {
            id: "drv_rec_edge".into(),
            drive_id: "drv_rec_edge".into(),
            parent_id: String::new(),
            name: "RecEdgeDrive".into(),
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
            drive_id: "drv_rec_edge".into(),
            parent_id: "drv_rec_edge".into(),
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
            id: "file_m1".into(),
            drive_id: "drv_rec_edge".into(),
            parent_id: "dir_movies".into(),
            name: "Movie1.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "m1".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_account(&make_test_sa_account("acc1", "proj1", true))
        .await
        .unwrap();
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allowed_dir]);

    let make_outcome =
        |token_before: &str, pending_tok: &str| crate::engine::tree_pull::TreeRebuildOutcome {
            drive: drive.clone(),
            token_before: token_before.to_string(),
            window_change_count: 0,
            needs_reconcile: false,
            rclone_hints: Vec::new(),
            changed_paths: Vec::new(),
            has_unresolved_delete: false,
            pending_window_token: Some(pending_tok.to_string()),
            deferred_window_changes: Vec::new(),
        };

    let make_task = |id: &str, out_dir: &std::path::Path, mc_id: &str| {
        let mut t = make_test_meta_task("drv_rec_edge", out_dir, &mount_dir);
        t.id = id.into();
        t.name = id.into();
        t.cloud_monitor_path = "/RecEdgeDrive/Movies".into();
        t.cloud_monitor_folder_id = "dir_movies".into();
        t.mount_check_group_id = mc_id.into();
        t.download_missing_meta = false;
        t
    };

    let bad_task = make_task("t_bad_mount", &strm_bad_dir, "mc-bad");
    let ok_task = make_task("t_ok_mount", &strm_ok_dir, "mc-ok");
    db.upsert_task(&bad_task).await.unwrap();
    db.upsert_task(&ok_task).await.unwrap();

    // All-unhealthy mounts return false and keep pending_window_token deferred.
    let (ok_all_bad, reports_bad, _) = coord
        .reconcile_tasks_after_tree_rebuild(
            "drv_rec_edge",
            make_outcome("tok_100", "tok_150"),
            vec![bad_task.clone()],
            &cfg,
            None,
        )
        .await
        .unwrap();
    assert!(!ok_all_bad);
    assert!(reports_bad.is_empty());
    assert_eq!(
        db.get_drive("drv_rec_edge")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    // Mixed healthy + unhealthy mounts still reconcile healthy task while deferring token commit.
    let (ok_mixed, reports_mixed, _) = coord
        .reconcile_tasks_after_tree_rebuild(
            "drv_rec_edge",
            make_outcome("tok_100", "tok_150"),
            vec![bad_task, ok_task.clone()],
            &cfg,
            None,
        )
        .await
        .unwrap();
    assert!(!ok_mixed);
    assert_eq!(reports_mixed.len(), 1);
    assert!(strm_ok_dir.join("Movie1.strm").exists());
    assert_eq!(
        db.get_drive("drv_rec_edge")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    // Pre-cancelled JobControl bails immediately without committing pending_window_token.
    let cancelled = crate::job_control::JobControl::new();
    cancelled.cancel();
    let cancel_err = coord
        .reconcile_tasks_after_tree_rebuild(
            "drv_rec_edge",
            make_outcome("tok_100", "tok_150"),
            vec![ok_task],
            &cfg,
            Some(&cancelled),
        )
        .await
        .expect_err("pre-cancelled parent_ctrl must bail");
    assert!(cancel_err.to_string().contains("任务已取消"));
    assert_eq!(
        db.get_drive("drv_rec_edge")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    // Empty tasks commits deferred pending_window_token unlocked and returns true.
    let (ok_empty, reports_empty, _) = coord
        .reconcile_tasks_after_tree_rebuild(
            "drv_rec_edge",
            make_outcome("tok_100", "tok_150"),
            Vec::new(),
            &cfg,
            None,
        )
        .await
        .unwrap();
    assert!(ok_empty);
    assert!(reports_empty.is_empty());
    assert_eq!(
        db.get_drive("drv_rec_edge")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_150"
    );

    coord.shutdown_log_writer().await;
}
