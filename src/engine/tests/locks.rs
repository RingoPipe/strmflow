use super::*;
use crate::db::Database;
use crate::engine::locks::lock_mutex_owned_cancellable;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_maintenance_lock_does_not_block_drive_lock_during_phase1_or_dedupe() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let maint_lock = coord.maintenance_lock_for_drive("drv_m1");
    let maint_guard = maint_lock.lock().await;

    // A second maintenance job on the same drive must be serialized.
    let maint_lock_2 = coord.maintenance_lock_for_drive("drv_m1");
    assert!(
        maint_lock_2.try_lock().is_err(),
        "concurrent maintenance job on the same drive must wait on maintenance_lock_for_drive"
    );

    // Meanwhile, an incoming webhook / incremental sync on the same drive MUST acquire drive_locks immediately.
    let drive_lock = coord.lock_for_drive("drv_m1");
    let drive_guard = drive_lock.try_lock();
    assert!(
        drive_guard.is_ok(),
        "drive_locks must remain free while a maintenance job holds maintenance_lock_for_drive"
    );
    drop(drive_guard);

    drop(maint_guard);
    assert!(maint_lock_2.try_lock().is_ok());
}

#[tokio::test]
async fn test_incremental_lock_serializes_concurrent_syncs_without_blocking_drive_lock() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let inc_lock = coord.incremental_lock_for_drive("drv_inc1");
    let inc_guard = inc_lock.lock().await;

    // A second overlapping incremental sync on the same drive must wait on `drive_incremental_locks`
    // instead of duplicating the `[T0 -> T1]` fetch/Rclone barrier.
    let inc_lock_2 = coord.incremental_lock_for_drive("drv_inc1");
    assert!(
        inc_lock_2.try_lock().is_err(),
        "overlapping incremental syncs on the same drive must serialize on drive_incremental_locks"
    );

    // Meanwhile, `drive_locks` remains free during the unlocked Rclone barrier wait.
    let drive_lock = coord.lock_for_drive("drv_inc1");
    let drive_guard = drive_lock.try_lock();
    assert!(
        drive_guard.is_ok(),
        "drive_locks must remain free while drive_incremental_locks is held across Rclone waits"
    );
    drop(drive_guard);

    drop(inc_guard);
    assert!(inc_lock_2.try_lock().is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_drive_locks_mutual_exclusion_and_cross_drive_parallelism() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // 1. Mutual exclusion for the same drive_id.
    let active_same = Arc::new(AtomicUsize::new(0));
    let max_same = Arc::new(AtomicUsize::new(0));
    let start_barrier = Arc::new(tokio::sync::Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let c = coord.clone();
        let active = active_same.clone();
        let max_seen = max_same.clone();
        let barrier = start_barrier.clone();
        handles.push(tokio::spawn(async move {
            barrier.wait().await;
            let lock = c.lock_for_drive("drv_same");
            let _guard = lock.lock().await;
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(now, Ordering::SeqCst);
            tokio::task::yield_now().await;
            active.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    assert_eq!(
        max_same.load(Ordering::SeqCst),
        1,
        "same drive_id must never overlap inside lock_for_drive"
    );

    // 2. Different drives must acquire independently in parallel.
    let parallel_barrier = Arc::new(tokio::sync::Barrier::new(2));
    let c1 = coord.clone();
    let b1 = parallel_barrier.clone();
    let h1 = tokio::spawn(async move {
        let lock = c1.lock_for_drive("drv_alpha");
        let _guard = lock.lock().await;
        b1.wait().await;
    });
    let c2 = coord.clone();
    let b2 = parallel_barrier.clone();
    let h2 = tokio::spawn(async move {
        let lock = c2.lock_for_drive("drv_beta");
        let _guard = lock.lock().await;
        b2.wait().await;
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        h1.await.unwrap();
        h2.await.unwrap();
    })
    .await
    .expect("locks for distinct drives must not block each other");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_strm_dir_locks_normalization_overlap_mapping_roots_and_cancellation() {
    // 1. Lexical path normalization: `.`, `..`, duplicate `/`, and `\\?\` / `//?/` verbatim prefixes.
    let case_insensitive_os = cfg!(any(windows, target_os = "macos"));
    let expected_media_strm = if case_insensitive_os {
        "/media/strm"
    } else {
        "/Media/strm"
    };
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("/Media//a/../strm/./")),
        expected_media_strm
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("/Media/strm/")),
        expected_media_strm
    );
    assert_eq!(SyncCoordinator::normalize_strm_dir_key(Path::new("/")), "/");
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("   ")),
        ""
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new(r"\\?\C:\Media\strm\sub\..")),
        if case_insensitive_os {
            "c:/media/strm"
        } else {
            "C:/Media/strm"
        }
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("//?/C:/Media//strm/")),
        if case_insensitive_os {
            "c:/media/strm"
        } else {
            "C:/Media/strm"
        }
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("//?/UNC/server/share//dir/.")),
        "//server/share/dir"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(
            Path::new(r"\\.\C:\Media\strm"),
            false
        ),
        "C:/Media/strm"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(Path::new(r"\\.\C:\Media\strm"), true),
        "c:/media/strm"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(
            Path::new(r"\\.\UNC\server\share\dir"),
            false
        ),
        "//server/share/dir"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(Path::new("//Media"), false),
        "/Media"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(Path::new("//Media/strm"), false),
        "/Media/strm"
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key_for_platform(Path::new("//Host/Share/Dir"), true),
        "//host/share/dir"
    );

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Parent/child overlap serialization + sibling non-overlap concurrency.
    let parent_guard = coord
        .try_lock_strm_dir(Path::new("/Media/strm"))
        .expect("initial lock on /Media/strm must succeed");
    assert!(
        coord
            .try_lock_strm_dir(Path::new("/Media/strm/sub"))
            .is_none(),
        "child /Media/strm/sub must be blocked while parent /Media/strm is locked"
    );
    assert!(
        coord
            .try_lock_strm_dir(Path::new("/Media//a/../strm/deep/leaf"))
            .is_none(),
        "normalized nested descendant must be blocked while parent is locked"
    );
    let sibling_guard = coord
        .try_lock_strm_dir(Path::new("/Media/strm2"))
        .expect("disjoint sibling /Media/strm2 must NOT be blocked by /Media/strm");
    drop(sibling_guard);
    drop(parent_guard);

    // Mixed-case APFS/NTFS lock keys serialize on macOS and Windows while staying distinct on Linux.
    let mixed_case_guard = coord
        .try_lock_strm_dir(Path::new("/Users/Test/Media"))
        .expect("initial lock on /Users/Test/Media must succeed");
    if case_insensitive_os {
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("/Users/Test/Media")),
            SyncCoordinator::normalize_strm_dir_key(Path::new("/users/test/media"))
        );
        assert!(
            coord
                .try_lock_strm_dir(Path::new("/users/test/media"))
                .is_none(),
            "mixed-case equivalent path must be serialized on case-insensitive OS"
        );
        assert!(
            coord
                .try_lock_strm_dir(Path::new("/users/test/media/sub"))
                .is_none(),
            "mixed-case descendant path must be serialized on case-insensitive OS"
        );
    } else {
        assert_ne!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("/Users/Test/Media")),
            SyncCoordinator::normalize_strm_dir_key(Path::new("/users/test/media"))
        );
        let lower_guard = coord
            .try_lock_strm_dir(Path::new("/users/test/media"))
            .expect("distinct-case path must not collide on case-sensitive Linux");
        drop(lower_guard);
    }
    drop(mixed_case_guard);

    let child_guard = coord
        .try_lock_strm_dir(Path::new("/Media/strm/sub"))
        .expect("lock on child /Media/strm/sub must succeed after parent drop");
    assert!(
        coord.try_lock_strm_dir(Path::new("/Media/strm")).is_none(),
        "parent /Media/strm must be blocked while child /Media/strm/sub is locked"
    );
    drop(child_guard);

    // 3. `collect_task_strm_roots` includes absolute `folder_mappings[*].strm_sub_dir` roots.
    let other_movies = if cfg!(windows) {
        "D:/OtherDisk/movies"
    } else {
        "/OtherDisk/movies"
    };
    let other_movies_4k = if cfg!(windows) {
        "D:/OtherDisk/movies/4k"
    } else {
        "/OtherDisk/movies/4k"
    };
    let other_movies_sub = if cfg!(windows) {
        "D:/OtherDisk/movies/sub"
    } else {
        "/OtherDisk/movies/sub"
    };
    let other_shows = if cfg!(windows) {
        "D:/OtherDisk/shows"
    } else {
        "/OtherDisk/shows"
    };
    let task = SyncTask {
        id: "t_roots".into(),
        name: "RootsTask".into(),
        enabled: true,
        drive_id: "drv_roots".into(),
        cloud_monitor_path: "Drive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: "/Media/base".into(),
        folder_mappings: vec![
            TaskFolderMapping {
                cloud_path: "Drive/Anime".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "anime".into(),
                local_mount_path: String::new(),
            },
            TaskFolderMapping {
                cloud_path: "Drive/Movies".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: other_movies.into(),
                local_mount_path: String::new(),
            },
        ],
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
    let roots = SyncCoordinator::collect_task_strm_roots(&task);
    let multi_guard = coord
        .lock_for_strm_dirs_cancellable(&roots, None)
        .await
        .expect("multi-root lock must succeed");
    assert!(
        coord
            .try_lock_strm_dir(Path::new("/Media/base/anime"))
            .is_none(),
        "base/anime must be covered by base lock"
    );
    assert!(
        coord
            .try_lock_strm_dir(Path::new(other_movies_4k))
            .is_none(),
        "absolute strm_sub_dir {} and its children must be locked",
        other_movies
    );
    assert!(
        coord.try_lock_strm_dir(Path::new(other_shows)).is_some(),
        "unrelated {} must remain unlocked",
        other_shows
    );

    // `JobControl` cancellation immediately aborts contended `strm_dir_locks` and `drive_locks`.
    let ctrl_fs = Arc::new(JobControl::new());
    let c_fs = coord.clone();
    let ctrl_fs_bg = ctrl_fs.clone();
    let fs_started = Arc::new(tokio::sync::Notify::new());
    let fs_started_bg = fs_started.clone();
    let fs_waiter = tokio::spawn(async move {
        fs_started_bg.notify_one();
        c_fs.lock_for_strm_dir_cancellable(Path::new(other_movies_sub), Some(&ctrl_fs_bg))
            .await
    });
    fs_started.notified().await;
    tokio::task::yield_now().await;
    ctrl_fs.cancel();
    let fs_res = tokio::time::timeout(Duration::from_secs(2), fs_waiter)
        .await
        .expect("cancelled strm_dir_locks waiter must wake immediately")
        .unwrap();
    assert!(
        fs_res.is_err(),
        "cancelled strm_dir_locks wait must return Err"
    );
    drop(multi_guard);

    let drive_lock = coord.lock_for_drive("drv_cancel_lock");
    let _drive_held = drive_lock.lock().await;
    let ctrl_drv = Arc::new(JobControl::new());
    let drive_lock_bg = drive_lock.clone();
    let ctrl_drv_bg = ctrl_drv.clone();
    let drv_started = Arc::new(tokio::sync::Notify::new());
    let drv_started_bg = drv_started.clone();
    let drv_waiter = tokio::spawn(async move {
        drv_started_bg.notify_one();
        lock_mutex_owned_cancellable(drive_lock_bg, Some(&ctrl_drv_bg)).await
    });
    drv_started.notified().await;
    tokio::task::yield_now().await;
    ctrl_drv.cancel();
    let drv_res = tokio::time::timeout(Duration::from_secs(2), drv_waiter)
        .await
        .expect("cancelled drive_locks waiter must wake immediately")
        .unwrap();
    assert!(
        drv_res.is_err(),
        "cancelled drive_locks wait must return Err"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_multi_operation_overlapping_strm_roots_stress_under_pause_resume_cancel() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use chrono::Utc;
    use serde_json::json;

    let tmp = tempfile::TempDir::new().unwrap();
    let parent_strm = tmp.path().join("strm");
    let child_strm = parent_strm.join("movies").join("4k");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&child_strm).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp.path().join("multi_lock_stress.db")).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(json!({
                    "access_token": "mock_stress_token",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(json!({ "startPageToken": "tok_200" })) }),
        )
        .route(
            "/drive/v3/files",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Json(json!({
                    "files": [
                        {
                            "id": "dir_movies",
                            "name": "Movies",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_stress"],
                            "trashed": false
                        },
                        {
                            "id": "dir_4k",
                            "name": "4K",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["dir_movies"],
                            "trashed": false
                        },
                        {
                            "id": "vid_1",
                            "name": "Feature.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["dir_4k"],
                            "size": "1048576",
                            "md5Checksum": "md5_feature",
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
                tokio::time::sleep(Duration::from_millis(5)).await;
                Json(json!({
                    "newStartPageToken": "tok_201",
                    "changes": []
                }))
            }),
        );

    let (base_url, srv) = spawn_mock_axum_server(app).await;

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 200.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));
    coord.gdrive.set_test_drive_api_base(base_url.clone());

    let acc = make_test_sa_account_with_token_uri("acc_stress", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_stress".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "fixed".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "StressDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let seed_nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_stress".into(),
            parent_id: "drv_stress".into(),
            name: "Movies".into(),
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
            id: "dir_4k".into(),
            drive_id: "drv_stress".into(),
            parent_id: "dir_movies".into(),
            name: "4K".into(),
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
            id: "vid_1".into(),
            drive_id: "drv_stress".into(),
            parent_id: "dir_4k".into(),
            name: "Feature.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1048576,
            md5_checksum: "md5_feature".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &seed_nodes).await.unwrap();

    // Parent task uses parent_strm with a folder mapping pointing at movies; child task targets parent_strm/movies/4k.
    let mut parent_task = make_test_meta_task("drv_stress", &parent_strm, &mount_dir);
    parent_task.id = "task_parent_stress".into();
    parent_task.name = "ParentStressTask".into();
    parent_task.cloud_monitor_path = "/StressDrive".into();
    parent_task.download_missing_meta = false;
    parent_task.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "StressDrive/Movies".into(),
        cloud_folder_id: "dir_movies".into(),
        strm_sub_dir: parent_strm.join("movies").to_string_lossy().to_string(),
        local_mount_path: String::new(),
    }];
    db.upsert_task(&parent_task).await.unwrap();

    let mut child_task = make_test_meta_task("drv_stress", &child_strm, &mount_dir);
    child_task.id = "task_child_stress".into();
    child_task.name = "ChildStressTask".into();
    child_task.cloud_monitor_path = "/StressDrive/Movies/4K".into();
    child_task.download_missing_meta = false;
    db.upsert_task(&child_task).await.unwrap();

    // Seed pending approval batches targeting files inside the overlapping child root.
    for i in 0..4 {
        let p = child_strm.join(format!("orphan_{}.strm", i));
        std::fs::write(&p, format!("/mnt/orphan_{}.mkv", i)).unwrap();
        let batch = PendingApprovalBatch {
            id: format!("stress_batch_{}", i),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: child_task.id.clone(),
            task_name: child_task.name.clone(),
            created_at: Utc::now(),
            reason: "stress test".into(),
            breaker_meta: None,
            delete_strm_paths: vec![p.to_string_lossy().to_string()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        db.save_pending_approval(&batch).await.unwrap();
    }

    let stress_done = Arc::new(tokio::sync::Notify::new());
    let done_ctrl = stress_done.clone();
    let coord_ctrl = coord.clone();
    let controller = tokio::spawn(async move {
        for round in 0..12 {
            let jobs = coord_ctrl.list_active_jobs();
            for j in jobs {
                if j.can_pause && round % 3 == 0 {
                    let _ = coord_ctrl.pause_job(&j.id);
                    tokio::task::yield_now().await;
                    let _ = coord_ctrl.resume_job(&j.id);
                } else if j.can_cancel && round % 3 == 2 {
                    let _ = coord_ctrl.cancel_job(&j.id);
                }
            }
            tokio::select! {
                _ = done_ctrl.notified() => break,
                _ = tokio::time::sleep(Duration::from_millis(8)) => {}
            }
        }
    });

    let start_barrier = Arc::new(tokio::sync::Barrier::new(5));
    let mut workers = Vec::new();

    // Worker: full-tree pulls on the shared drive.
    {
        let c = coord.clone();
        let b = start_barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c.pull_drive_full_tree("drv_stress").await;
            }
        }));
    }
    // Worker: incremental syncs on the shared drive.
    {
        let c = coord.clone();
        let b = start_barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..4 {
                let _ = c
                    .run_drive_incremental_sync("drv_stress", "StressInc", false)
                    .await;
            }
        }));
    }
    // Worker: parent-root full syncs.
    {
        let c = coord.clone();
        let b = start_barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c
                    .run_task_full_sync(
                        "task_parent_stress",
                        SyncTriggerMode::FullTree,
                        false,
                        false,
                    )
                    .await;
            }
        }));
    }
    // Worker: child-root full syncs.
    {
        let c = coord.clone();
        let b = start_barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c
                    .run_task_full_sync(
                        "task_child_stress",
                        SyncTriggerMode::FullTree,
                        false,
                        false,
                    )
                    .await;
            }
        }));
    }
    // Worker: overlapping pending batch approvals (including duplicate attempts).
    {
        let c = coord.clone();
        let b = start_barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for i in 0..4 {
                let bid = format!("stress_batch_{}", i);
                let _ = c.approve_pending_batch(&bid).await;
            }
        }));
    }

    tokio::time::timeout(Duration::from_secs(15), async {
        for w in workers {
            w.await.expect("stress worker must not panic");
        }
        stress_done.notify_waiters();
        controller.await.expect("controller task must not panic");
    })
    .await
    .expect("multi-operation stress test must finish without deadlock");

    drop(srv);

    // All active jobs and locks must be completely released after the stress run.
    assert!(!coord.has_active_work());
    assert!(coord
        .maintenance_lock_for_drive("drv_stress")
        .try_lock()
        .is_ok());
    assert!(coord
        .incremental_lock_for_drive("drv_stress")
        .try_lock()
        .is_ok());
    assert!(coord.try_lock_strm_dir(&parent_strm).is_some());
    assert!(coord.lock_for_drive("drv_stress").try_lock().is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_try_lock_for_strm_dirs_ready_first_disjoint_tasks() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("disjoint_locks.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let root_a = tmp_dir.path().join("strm_a");
    let root_b = tmp_dir.path().join("strm_b");
    let task_a = make_test_meta_task("drv_disjoint", &root_a, tmp_dir.path());
    let task_b = make_test_meta_task("drv_disjoint", &root_b, tmp_dir.path());
    let roots_a = SyncCoordinator::collect_task_strm_roots(&task_a);
    let roots_b = SyncCoordinator::collect_task_strm_roots(&task_b);

    // Hold Task A's directory lock.
    let guard_a = coord
        .try_lock_for_strm_dirs(&roots_a)
        .expect("initial lock for Task A must succeed");

    // Task A is contended, while disjoint Task B is immediately ready.
    assert!(
        coord.try_lock_for_strm_dirs(&roots_a).is_none(),
        "locked Task A roots must report contended"
    );
    let guard_b = coord
        .try_lock_for_strm_dirs(&roots_b)
        .expect("disjoint Task B roots must acquire immediately without blocking on Task A");
    assert!(
        coord.try_lock_for_strm_dirs(&roots_b).is_none(),
        "Task B roots must be mutually exclusive while held"
    );

    // Dropping Task B releases only Task B; Task A stays locked until guard_a drops.
    drop(guard_b);
    assert!(coord.try_lock_for_strm_dirs(&roots_b).is_some());
    assert!(coord.try_lock_for_strm_dirs(&roots_a).is_none());

    drop(guard_a);
    assert!(coord.try_lock_for_strm_dirs(&roots_a).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_lock_ordering_stress_overlapping_and_disjoint_dirs() {
    use axum::{routing::get, routing::post, Json, Router};
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("stress_ord.db")).unwrap();
    let parent_strm = tmp_dir.path().join("strm_parent");
    let child_strm = parent_strm.join("movies").join("4k");
    let disjoint_strm = tmp_dir.path().join("strm_disjoint_tv");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&child_strm).unwrap();
    std::fs::create_dir_all(&disjoint_strm).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_ord", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(json!({ "startPageToken": "tok_300" })) }),
        )
        .route(
            "/drive/v3/files",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(4)).await;
                Json(json!({
                    "files": [
                        {
                            "id": "dir_movies",
                            "name": "Movies",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_ord"],
                            "trashed": false
                        },
                        {
                            "id": "dir_4k",
                            "name": "4K",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["dir_movies"],
                            "trashed": false
                        },
                        {
                            "id": "dir_tv",
                            "name": "TV",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_ord"],
                            "trashed": false
                        },
                        {
                            "id": "vid_m1",
                            "name": "Movie1.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["dir_4k"],
                            "size": "1048576",
                            "md5Checksum": "md5_m1",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        },
                        {
                            "id": "vid_tv1",
                            "name": "Episode1.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["dir_tv"],
                            "size": "1048576",
                            "md5Checksum": "md5_tv1",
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
                tokio::time::sleep(Duration::from_millis(4)).await;
                Json(json!({
                    "newStartPageToken": "tok_301",
                    "changes": []
                }))
            }),
        );

    let (base_url, srv) = spawn_mock_axum_server(app).await;

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_ord", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_ord".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "fixed".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "OrdDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_300".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 5,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    let seed_nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_ord".into(),
            parent_id: "drv_ord".into(),
            name: "Movies".into(),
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
            id: "dir_4k".into(),
            drive_id: "drv_ord".into(),
            parent_id: "dir_movies".into(),
            name: "4K".into(),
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
            id: "dir_tv".into(),
            drive_id: "drv_ord".into(),
            parent_id: "drv_ord".into(),
            name: "TV".into(),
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
            id: "vid_m1".into(),
            drive_id: "drv_ord".into(),
            parent_id: "dir_4k".into(),
            name: "Movie1.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1048576,
            md5_checksum: "md5_m1".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "vid_tv1".into(),
            drive_id: "drv_ord".into(),
            parent_id: "dir_tv".into(),
            name: "Episode1.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1048576,
            md5_checksum: "md5_tv1".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &seed_nodes).await.unwrap();

    let mut parent_task = make_test_meta_task("drv_ord", &parent_strm, &mount_dir);
    parent_task.id = "task_ord_parent".into();
    parent_task.cloud_monitor_path = "/OrdDrive/Movies".into();
    parent_task.cloud_monitor_folder_id = "dir_movies".into();
    parent_task.download_missing_meta = false;
    db.upsert_task(&parent_task).await.unwrap();

    let mut child_task = make_test_meta_task("drv_ord", &child_strm, &mount_dir);
    child_task.id = "task_ord_child".into();
    child_task.cloud_monitor_path = "/OrdDrive/Movies/4K".into();
    child_task.cloud_monitor_folder_id = "dir_4k".into();
    child_task.download_missing_meta = false;
    db.upsert_task(&child_task).await.unwrap();

    let mut disjoint_task = make_test_meta_task("drv_ord", &disjoint_strm, &mount_dir);
    disjoint_task.id = "task_ord_disjoint".into();
    disjoint_task.cloud_monitor_path = "/OrdDrive/TV".into();
    disjoint_task.cloud_monitor_folder_id = "dir_tv".into();
    disjoint_task.download_missing_meta = false;
    db.upsert_task(&disjoint_task).await.unwrap();

    let barrier = Arc::new(tokio::sync::Barrier::new(6));
    let mut workers = Vec::new();

    // Maintenance: full tree pulls
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c.pull_drive_full_tree("drv_ord").await;
            }
        }));
    }
    // Live incremental syncs
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..4 {
                let _ = c
                    .run_drive_incremental_sync("drv_ord", "OrdInc", false)
                    .await;
            }
        }));
    }
    // Dry-run incremental syncs
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..4 {
                let _ = c
                    .run_drive_incremental_sync("drv_ord", "OrdDry", true)
                    .await;
            }
        }));
    }
    // Overlapping parent full syncs
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c
                    .run_task_full_sync("task_ord_parent", SyncTriggerMode::FullTree, false, false)
                    .await;
            }
        }));
    }
    // Overlapping child full syncs
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for _ in 0..3 {
                let _ = c
                    .run_task_full_sync("task_ord_child", SyncTriggerMode::FullTree, false, false)
                    .await;
            }
        }));
    }
    // Disjoint TV full syncs (live + dry run)
    {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for i in 0..4 {
                let _ = c
                    .run_task_full_sync(
                        "task_ord_disjoint",
                        SyncTriggerMode::FullTree,
                        false,
                        i % 2 == 1,
                    )
                    .await;
            }
        }));
    }

    tokio::time::timeout(Duration::from_secs(15), async {
        for w in workers {
            w.await.expect("lock-ordering stress worker must not panic");
        }
    })
    .await
    .expect(
        "concurrent overlapping & disjoint full/incremental/maintenance stress must not deadlock",
    );

    drop(srv);
    assert!(!coord.has_active_work());
    assert!(coord
        .maintenance_lock_for_drive("drv_ord")
        .try_lock()
        .is_ok());
    assert!(coord
        .incremental_lock_for_drive("drv_ord")
        .try_lock()
        .is_ok());
    assert!(coord.try_lock_strm_dir(&parent_strm).is_some());
    assert!(coord.try_lock_strm_dir(&disjoint_strm).is_some());
    assert!(coord.lock_for_drive("drv_ord").try_lock().is_ok());
}

#[tokio::test]
async fn test_strm_dir_and_drive_locks_pre_cancelled_job_control_fails_immediately() {
    let (_tmp, _db, coord) = open_test_coordinator("pre_cancel_locks.db");
    let root = _tmp.path().join("strm_root");
    let child = root.join("Season 1");
    std::fs::create_dir_all(&child).unwrap();

    let ctrl = JobControl::new();
    ctrl.cancel();

    // Uncontended strm_dir_locks and drive_locks must still fail immediately when pre-cancelled.
    assert!(coord
        .lock_for_strm_dir_cancellable(&root, Some(&ctrl))
        .await
        .is_err());
    assert!(coord
        .lock_for_strm_dirs_cancellable(&[root.clone(), child.clone()], Some(&ctrl))
        .await
        .is_err());
    assert!(
        coord.try_lock_strm_dir(&root).is_some(),
        "failed pre-cancelled acquisition must not leave strm_dir_locks held"
    );

    let drive_lock = coord.lock_for_drive("drv_pre_cancel");
    assert!(
        lock_mutex_owned_cancellable(drive_lock.clone(), Some(&ctrl))
            .await
            .is_err()
    );
    assert!(
        drive_lock.try_lock().is_ok(),
        "failed pre-cancelled acquisition must not leave drive_locks held"
    );

    // Contended locks must also fail immediately without waiting for release.
    let _held_dir = coord
        .lock_for_strm_dir_cancellable(&root, None)
        .await
        .unwrap();
    let _held_drive = drive_lock.lock().await;
    assert!(tokio::time::timeout(
        Duration::from_secs(2),
        coord.lock_for_strm_dir_cancellable(&child, Some(&ctrl)),
    )
    .await
    .expect("pre-cancelled contended strm_dir_locks must return immediately")
    .is_err());
    assert!(tokio::time::timeout(
        Duration::from_secs(2),
        lock_mutex_owned_cancellable(drive_lock.clone(), Some(&ctrl)),
    )
    .await
    .expect("pre-cancelled contended drive_locks must return immediately")
    .is_err());

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_strm_dir_locks_cancelled_waiter_does_not_starve_other_waiter() {
    let (_tmp, _db, coord) = open_test_coordinator("lock_no_starve.db");
    let root = _tmp.path().join("strm_root");
    let child_a = root.join("ShowA");
    let child_b = root.join("ShowB");
    std::fs::create_dir_all(&child_a).unwrap();
    std::fs::create_dir_all(&child_b).unwrap();

    let held_root = coord
        .lock_for_strm_dir_cancellable(&root, None)
        .await
        .unwrap();

    let ctrl_cancel = Arc::new(JobControl::new());
    let started_cancel = Arc::new(tokio::sync::Notify::new());
    let started_cancel_bg = started_cancel.clone();
    let coord_cancel = coord.clone();
    let child_a_bg = child_a.clone();
    let ctrl_cancel_bg = ctrl_cancel.clone();
    let cancelled_waiter = tokio::spawn(async move {
        started_cancel_bg.notify_one();
        coord_cancel
            .lock_for_strm_dir_cancellable(&child_a_bg, Some(&ctrl_cancel_bg))
            .await
    });

    let started_active = Arc::new(tokio::sync::Notify::new());
    let started_active_bg = started_active.clone();
    let coord_active = coord.clone();
    let child_b_bg = child_b.clone();
    let active_waiter = tokio::spawn(async move {
        started_active_bg.notify_one();
        coord_active
            .lock_for_strm_dir_cancellable(&child_b_bg, None)
            .await
    });

    started_cancel.notified().await;
    started_active.notified().await;
    tokio::task::yield_now().await;

    ctrl_cancel.cancel();
    let cancelled_res = tokio::time::timeout(Duration::from_secs(2), cancelled_waiter)
        .await
        .expect("cancelled waiter must exit promptly")
        .unwrap();
    assert!(cancelled_res.is_err());

    // Releasing the parent root lock must wake the remaining non-cancelled waiter.
    drop(held_root);
    let active_guard = tokio::time::timeout(Duration::from_secs(2), active_waiter)
        .await
        .expect("non-cancelled waiter must acquire lock after release without lost wakeup")
        .unwrap()
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&root).is_none(),
        "active waiter must hold overlapping child_b lock"
    );
    drop(active_guard);
    assert!(coord.try_lock_strm_dir(&root).is_some());

    coord.shutdown_log_writer().await;
}
