use super::super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::pool::ResolvedReadPool;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "current_thread")]
async fn test_apply_changes_to_task_with_pool_snapshot_offloads_path_validation() {
    use std::sync::atomic::AtomicU64;

    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm_offload");
    std::fs::create_dir_all(strm_dir.join("ShowA").join("Season 1")).unwrap();

    let db = Database::open(&tmp_dir.path().join("offload.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = GoogleAccount {
        id: "acc_offload".into(),
        name: "Acc".into(),
        email: "offload@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_offload".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let task = SyncTask {
        id: "task_offload".into(),
        name: "OffloadTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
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
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 500,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    let cfg = AppConfig::default();

    let mut changes = Vec::with_capacity(200);
    for i in 0..200 {
        let name = format!("S01E{:03}.mkv", i + 1);
        let new_path = format!("/MediaDrive/ShowA/Season 1/{}", name);
        let node = CloudNode {
            id: format!("vid_{}", i),
            drive_id: drive.drive_id.clone(),
            parent_id: "s1".into(),
            name: name.clone(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: format!("md5_{}", i),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        changes.push(ResolvedCloudChange {
            file_id: node.id.clone(),
            is_dir: false,
            old_path: None,
            new_path: Some(new_path),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(node),
            deleted_subtree_files: 0,
        });
    }

    let ready = Arc::new(tokio::sync::Notify::new());
    let stop = Arc::new(tokio::sync::Notify::new());
    let tick_notify = Arc::new(tokio::sync::Notify::new());
    let ticks = Arc::new(AtomicUsize::new(0));
    let max_gap_ms = Arc::new(AtomicU64::new(0));
    let ready_c = Arc::clone(&ready);
    let stop_c = Arc::clone(&stop);
    let tick_notify_c = Arc::clone(&tick_notify);
    let ticks_c = Arc::clone(&ticks);
    let max_gap_c = Arc::clone(&max_gap_ms);

    let probe_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(15));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        ready_c.notify_one();
        let mut last = Instant::now();
        loop {
            tokio::select! {
                biased;
                _ = stop_c.notified() => break,
                _ = interval.tick() => {
                    let now = Instant::now();
                    let gap = now.duration_since(last).as_millis() as u64;
                    last = now;
                    ticks_c.fetch_add(1, Ordering::Relaxed);
                    max_gap_c.fetch_max(gap, Ordering::Relaxed);
                    tick_notify_c.notify_waiters();
                }
            }
        }
    });

    ready.notified().await;
    let ticks_before = ticks.load(Ordering::Relaxed);

    let snapshot = crate::engine::overlay::IncrementalApplySnapshot::default();
    let mut cached_read_pool: Option<ResolvedReadPool> = None;
    let (stats, _, _, _) = coord
        .apply_changes_to_task_with_pool_snapshot(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "TestOffload",
                dry_run: false,
            },
            &snapshot,
            &mut cached_read_pool,
            None,
            None,
        )
        .await
        .unwrap();

    while ticks.load(Ordering::Relaxed) <= ticks_before {
        let notified = tick_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if ticks.load(Ordering::Relaxed) > ticks_before {
            break;
        }
        notified.await;
    }

    stop.notify_one();
    probe_handle.await.unwrap();
    let ticks_after = ticks.load(Ordering::Relaxed);

    assert_eq!(stats.strm_created, 200);
    assert!(stats.errors.is_empty());
    assert!(
        ticks_after > ticks_before,
        "Tokio timer probe must make progress on current_thread runtime during apply_changes_to_task_with_pool_snapshot"
    );
    assert!(
        max_gap_ms.load(Ordering::Relaxed) < 600,
        "worker probe gap too high ({} ms), indicating blocking path validation on Tokio worker",
        max_gap_ms.load(Ordering::Relaxed)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_disjoint_task_applies_without_blocking_on_locked_task() {
    use axum::{routing::get, routing::post, Json, Router};
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_disjoint.db")).unwrap();
    let strm_dir_a = tmp_dir.path().join("strm_a");
    let strm_dir_b = tmp_dir.path().join("strm_b");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir_a).unwrap();
    std::fs::create_dir_all(&strm_dir_b).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_disj", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_101",
                    "changes": [
                        {
                            "fileId": "vid_a1",
                            "removed": false,
                            "file": {
                                "id": "vid_a1",
                                "name": "MovieA.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_a"],
                                "size": "2048",
                                "md5Checksum": "md5_a1",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "vid_b1",
                            "removed": false,
                            "file": {
                                "id": "vid_b1",
                                "name": "ShowB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_b"],
                                "size": "2048",
                                "md5Checksum": "md5_b1",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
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
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_disj", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_disj".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DisjDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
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
                id: "dir_a".into(),
                drive_id: "drv_disj".into(),
                parent_id: "drv_disj".into(),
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
                id: "dir_b".into(),
                drive_id: "drv_disj".into(),
                parent_id: "drv_disj".into(),
                name: "TV".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    // Insert Task A first so ready-first scheduling must bypass locked Task A and apply Task B immediately.
    let mut task_a = make_test_meta_task("drv_disj", &strm_dir_a, &mount_dir);
    task_a.id = "task_a".into();
    task_a.name = "TaskA".into();
    task_a.cloud_monitor_path = "/DisjDrive/Movies".into();
    task_a.download_missing_meta = false;
    db.upsert_task(&task_a).await.unwrap();

    let mut task_b = make_test_meta_task("drv_disj", &strm_dir_b, &mount_dir);
    task_b.id = "task_b".into();
    task_b.name = "TaskB".into();
    task_b.cloud_monitor_path = "/DisjDrive/TV".into();
    task_b.download_missing_meta = false;
    db.upsert_task(&task_b).await.unwrap();

    // Hold `strm_dir_locks` for Task A.
    let guard_a = coord
        .try_lock_strm_dir(&strm_dir_a)
        .expect("must lock Task A strm_dir");

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_disj", "RealtimeWebhook", false)
            .await
    });

    // While Task A is still locked, Task B's STRM must be written immediately.
    let target_b = strm_dir_b.join("ShowB.strm");
    let target_a = strm_dir_a.join("MovieA.strm");
    tokio::time::timeout(Duration::from_secs(3), async {
        while !target_b.exists() {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect(
        "disjoint Task B must receive incremental updates while Task A's strm_dir_locks is held",
    );

    assert!(
        !target_a.exists(),
        "locked Task A must not be written while guard_a is held"
    );

    // Release Task A's lock -> Task A completes and incremental sync commits.
    drop(guard_a);
    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must finish after releasing Task A's lock")
        .unwrap()
        .unwrap();
    assert_eq!(reports.len(), 2);
    assert!(
        target_a.exists(),
        "Task A STRM must be created after unlock"
    );
    assert!(target_b.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_dry_run_skips_exclusive_locks() {
    use axum::{routing::get, routing::post, Json, Router};
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_dry.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_dry");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_dry", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_201",
                    "changes": [
                        {
                            "fileId": "vid_dry_1",
                            "removed": false,
                            "file": {
                                "id": "vid_dry_1",
                                "name": "DryMovie.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_dry"],
                                "size": "2048",
                                "md5Checksum": "md5_dry",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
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
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_dry", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_dry".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DryDrive".into(),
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
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_dry".into(),
            drive_id: "drv_inc_dry".into(),
            parent_id: "drv_inc_dry".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_inc_dry", &strm_dir, &mount_dir);
    task.id = "task_inc_dry".into();
    task.cloud_monitor_path = "/DryDrive/Movies".into();
    task.download_missing_meta = false;
    db.upsert_task(&task).await.unwrap();

    // Hold BOTH `drive_incremental_locks` and `strm_dir_locks`.
    let inc_lock = coord.incremental_lock_for_drive("drv_inc_dry");
    let _inc_guard = inc_lock.lock().await;
    let _fs_guard = coord
        .try_lock_strm_dir(&strm_dir)
        .expect("must lock strm_dir");

    let reports = tokio::time::timeout(
        Duration::from_secs(3),
        coord.run_drive_incremental_sync("drv_inc_dry", "ManualIncremental", true),
    )
    .await
    .expect("incremental dry_run must complete immediately even when exclusive locks are held")
    .unwrap();

    assert_eq!(reports.len(), 1);
    assert!(reports[0].dry_run);
    assert_eq!(reports[0].strm_created, 1);
    assert!(!strm_dir.join("DryMovie.strm").exists());
    assert_eq!(
        db.get_drive("drv_inc_dry")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200"
    );
}
