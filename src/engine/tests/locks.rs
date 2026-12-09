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
use uuid::Uuid;

#[tokio::test]
async fn test_maintenance_lock_does_not_block_drive_lock_during_phase1_or_dedupe() {
    let tmp_dir = std::env::temp_dir().join(format!("sf_maint_lock_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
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

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_incremental_lock_serializes_concurrent_syncs_without_blocking_drive_lock() {
    let tmp_dir = std::env::temp_dir().join(format!("sf_inc_lock_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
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

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_drive_locks_mutual_exclusion_and_cross_drive_parallelism() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_drive_locks_test_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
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

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_strm_dir_locks_normalization_overlap_mapping_roots_and_cancellation() {
    // 1. Lexical path normalization: `.`, `..`, duplicate `/`, and `\\?\` / `//?/` verbatim prefixes.
    let expected_media_strm = if cfg!(windows) {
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
        if cfg!(windows) {
            "c:/media/strm"
        } else {
            "C:/Media/strm"
        }
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("//?/C:/Media//strm/")),
        if cfg!(windows) {
            "c:/media/strm"
        } else {
            "C:/Media/strm"
        }
    );
    assert_eq!(
        SyncCoordinator::normalize_strm_dir_key(Path::new("//?/UNC/server/share//dir/.")),
        "//server/share/dir"
    );

    let tmp_dir = std::env::temp_dir().join(format!("sf_strm_locks_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // 2. Parent/child overlap serialization + sibling non-overlap concurrency.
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

    // 4. `JobControl` cancellation immediately aborts contended `strm_dir_locks` and `drive_locks`.
    let ctrl_fs = Arc::new(JobControl::new());
    let c_fs = coord.clone();
    let ctrl_fs_bg = ctrl_fs.clone();
    let fs_waiter = tokio::spawn(async move {
        c_fs.lock_for_strm_dir_cancellable(Path::new(other_movies_sub), Some(&ctrl_fs_bg))
            .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    ctrl_fs.cancel();
    let fs_res = tokio::time::timeout(Duration::from_millis(300), fs_waiter)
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
    let drv_waiter = tokio::spawn(async move {
        lock_mutex_owned_cancellable(drive_lock_bg, Some(&ctrl_drv_bg)).await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    ctrl_drv.cancel();
    let drv_res = tokio::time::timeout(Duration::from_millis(300), drv_waiter)
        .await
        .expect("cancelled drive_locks waiter must wake immediately")
        .unwrap();
    assert!(
        drv_res.is_err(),
        "cancelled drive_locks wait must return Err"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
