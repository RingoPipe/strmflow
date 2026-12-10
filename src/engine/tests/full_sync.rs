use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

#[tokio::test]
async fn test_full_tree_detects_duplicate_dir_and_file_conflicts_skip_vs_force() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_dup_guard_test_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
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
    };
    db.upsert_account(&acc).await.unwrap();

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
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir = |id: &str, pid: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_vid = |id: &str, pid: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 20 * 1024 * 1024,
        md5_checksum: format!("md5_{}", id),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let nodes = vec![
        mk_dir("anime", "drv1", "动漫"),
        // Case A: Duplicate Season 1 folders (3 siblings, one has ep01 & ep02)
        mk_dir("show_dup", "anime", "魔剑谭"),
        mk_dir("s1_a", "show_dup", "Season 1"),
        mk_dir("s1_b", "show_dup", "Season 1"),
        mk_dir("s1_c", "show_dup", "Season 1"),
        mk_vid("ep_existing", "s1_a", "E01.mkv"), // already exists locally -> must NOT be deleted or skipped as new conflict
        mk_vid("ep_new_dupdir", "s1_a", "E02.mkv"), // missing locally -> duplicate_dir conflict (count 3)
        // Case B: Normal folder with duplicate sibling file + normal file
        mk_dir("show_ok", "anime", "正常番剧"),
        mk_vid("dup_file_1", "show_ok", "E05.mkv"),
        mk_vid("dup_file_2", "show_ok", "E05.mkv"),
        mk_vid("normal_ep", "show_ok", "E06.mkv"),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // Pre-create E01.strm locally to prove existing STRM is preserved & not orphan-deleted
    let existing_strm = strm_dir.join("魔剑谭").join("Season 1").join("E01.strm");
    std::fs::create_dir_all(existing_strm.parent().unwrap()).unwrap();
    std::fs::write(&existing_strm, "/mnt/魔剑谭/Season 1/E01.mkv").unwrap();

    let task = SyncTask {
        id: "task1".into(),
        name: "DupGuardTask".into(),
        enabled: true,
        drive_id: "drv1".into(),
        cloud_monitor_path: "/pilipili2/动漫".into(),
        cloud_monitor_folder_id: "anime".into(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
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
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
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
    db.upsert_task(&task).await.unwrap();

    // 1. Default Skip policy: E06 created, E02 (duplicate_dir=3) & E05 (duplicate_file=2) skipped, E01 kept
    let rep_skip = coord
        .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
            task_id: "task1",
            mode: SyncTriggerMode::FullTree,
            refresh_cloud_tree_first: false,
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            mode_override: Some("TreeRebuildReconcile"),
            skip_empty_history: false,
        })
        .await
        .unwrap();
    assert_eq!(rep_skip.strm_created, 1);
    assert_eq!(rep_skip.strm_deleted, 0);
    assert_eq!(rep_skip.duplicate_conflicts_skipped, 2);
    assert_eq!(rep_skip.duplicate_conflicts.len(), 2);
    assert!(rep_skip.duplicate_conflicts.iter().any(|c| {
        c.rel_path == "魔剑谭/Season 1/E02.mkv"
            && c.conflict_kind == "duplicate_dir"
            && c.conflict_target == "魔剑谭/Season 1"
            && c.duplicate_count == 3
            && c.skipped
    }));
    assert!(rep_skip.duplicate_conflicts.iter().any(|c| {
        c.rel_path == "正常番剧/E05.mkv"
            && c.conflict_kind == "duplicate_file"
            && c.conflict_target == "正常番剧/E05.mkv"
            && c.duplicate_count == 2
            && c.skipped
    }));
    assert!(existing_strm.exists());
    assert!(strm_dir.join("正常番剧").join("E06.strm").exists());
    assert!(!strm_dir
        .join("魔剑谭")
        .join("Season 1")
        .join("E02.strm")
        .exists());
    assert!(!strm_dir.join("正常番剧").join("E05.strm").exists());

    // 2. ForceGenerate policy: E02 & E05 are now generated and recorded with skipped=false
    let rep_force = coord
        .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
            task_id: "task1",
            mode: SyncTriggerMode::FullTree,
            refresh_cloud_tree_first: false,
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::ForceGenerate,
            mode_override: Some("TreeRebuildReconcile"),
            skip_empty_history: false,
        })
        .await
        .unwrap();
    assert_eq!(rep_force.strm_created, 2);
    assert_eq!(rep_force.strm_deleted, 0);
    assert_eq!(rep_force.duplicate_conflicts_skipped, 0);
    assert_eq!(rep_force.duplicate_conflicts.len(), 2);
    assert!(rep_force.duplicate_conflicts.iter().all(|c| !c.skipped));
    assert!(strm_dir
        .join("魔剑谭")
        .join("Season 1")
        .join("E02.strm")
        .exists());
    assert!(strm_dir.join("正常番剧").join("E05.strm").exists());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "current_thread")]
async fn test_full_local_sync_offloads_to_blocking_pool() {
    let tmp_dir = std::env::temp_dir().join(format!("strmflow_full_local_bg_{}", Uuid::new_v4()));
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(mount_dir.join("MovieA")).unwrap();
    std::fs::write(mount_dir.join("MovieA/Film.mkv"), vec![0u8; 32]).unwrap();
    std::fs::write(mount_dir.join("MovieA/Film.nfo"), b"<movie/>").unwrap();

    let data_dir = tmp_dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("local.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let task = SyncTask {
        id: "task_local".into(),
        name: "LocalTask".into(),
        enabled: true,
        drive_id: String::new(),
        cloud_monitor_path: String::new(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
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
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::LocalMount,
        meta_exts: ".nfo".into(),
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let stats = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
        .await
        .unwrap();
    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.meta_downloaded, 1);
    assert!(strm_dir.join("MovieA/Film.strm").exists());
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("MovieA/Film.nfo")).unwrap(),
        "<movie/>"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_task_sync_releases_drive_lock_before_slow_downstream_webhook() {
    use axum::{routing::post, Router};

    let tmp_dir = std::env::temp_dir().join(format!("sf_lock_webhook_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(mount_dir.join("Movies")).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(mount_dir.join("Movies").join("Demo.mkv"), b"video").unwrap();

    let webhook_entered = Arc::new(tokio::sync::Notify::new());
    let webhook_release = Arc::new(tokio::sync::Notify::new());
    let entered_c = webhook_entered.clone();
    let release_c = webhook_release.clone();

    let app = Router::new().route(
        "/slow-hook",
        post(move || {
            let entered = entered_c.clone();
            let release = release_c.clone();
            async move {
                entered.notify_one();
                release.notified().await;
                axum::http::StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let data_dir = tmp_dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_slow".into(),
        name: "SlowHook".into(),
        enabled: true,
        url: format!("http://{}/slow-hook", addr),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let task = SyncTask {
        id: "task_slow_wh".into(),
        name: "SlowWebhookTask".into(),
        enabled: true,
        drive_id: "drv_conc".into(),
        cloud_monitor_path: "/Demo/Movies".into(),
        cloud_monitor_folder_id: String::new(),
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
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let coord_bg = coord.clone();
    let sync_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync_with_policy(
                "task_slow_wh",
                SyncTriggerMode::FullLocal,
                false,
                false,
                DuplicateStrmPolicy::Skip,
            )
            .await
    });

    // Wait until the sync has finished SQLite/STRM writes and entered the slow downstream webhook.
    tokio::time::timeout(Duration::from_secs(5), webhook_entered.notified())
        .await
        .expect("slow webhook should be invoked");

    // While the slow webhook is blocked, `drive_locks` for `drv_conc` MUST already be released
    // so an incoming real-time webhook or incremental sync can acquire it immediately.
    let drive_lock = coord.lock_for_drive("drv_conc");
    let acquired = drive_lock.try_lock();
    assert!(
        acquired.is_ok(),
        "drive_locks must NOT be held while downstream webhook is in progress"
    );
    drop(acquired);

    // Release the slow webhook and verify the sync completes cleanly.
    webhook_release.notify_one();
    let rep = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("sync should finish once webhook responds")
        .unwrap()
        .unwrap();
    assert_eq!(rep.strm_created, 1);
    assert!(strm_dir.join("Movies").join("Demo.strm").exists());

    server_handle.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_waits_for_drive_lock() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_approve_lock_test_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let strm_file = strm_dir.join("Movie.strm");
    std::fs::write(&strm_file, "/mnt/media/Movie.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let task = SyncTask {
        id: "task_approve_1".into(),
        name: "ApproveTask".into(),
        enabled: true,
        drive_id: "drv_approve_lock".into(),
        cloud_monitor_path: "/Drive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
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
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_lock_1".into(),
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "circuit breaker test".into(),
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Hold the drive lock simulating an active sync job.
    let drive_lock = coord.lock_for_drive("drv_approve_lock");
    let drive_guard = drive_lock.lock_owned().await;

    let c = coord.clone();
    let mut approve_handle =
        tokio::spawn(async move { c.approve_pending_batch("batch_lock_1").await });

    // Give the spawned approval task time to take the batch and block on lock_for_drive.
    let timed_out = tokio::time::timeout(Duration::from_millis(80), &mut approve_handle).await;
    assert!(
        timed_out.is_err(),
        "approve_pending_batch must wait while lock_for_drive is held"
    );
    assert!(
        strm_file.exists(),
        "local STRM file must not be deleted before drive lock is released"
    );

    // Release the drive lock and confirm approve_pending_batch completes and deletes the file.
    drop(drive_guard);
    let stats = tokio::time::timeout(Duration::from_secs(3), approve_handle)
        .await
        .expect("approve_pending_batch must complete after drive lock release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(
        !strm_file.exists(),
        "local STRM file must be deleted once drive lock is released"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_adaptive_slot_limiter_cap_backoff_cancellation_and_panic() {
    // 1. Concurrency cap enforcement (never exceeds cap, and utilizes full cap).
    let limiter = AdaptiveSlotLimiter::new(4);
    let ctrl = Arc::new(JobControl::new());
    let max_inflight = Arc::new(AtomicUsize::new(0));
    let full_cap_barrier = Arc::new(tokio::sync::Barrier::new(4));

    // First 4 tasks synchronize at full capacity; remaining 8 must wait for slots.
    let mut handles = Vec::new();
    for idx in 0..12usize {
        let lim = limiter.clone();
        let c = ctrl.clone();
        let max_seen = max_inflight.clone();
        let bar = full_cap_barrier.clone();
        handles.push(tokio::spawn(async move {
            let guard = lim.acquire(&c).await.expect("slot must be acquired");
            let cur = lim.inflight();
            assert!(cur <= 4, "inflight {} exceeded cap 4", cur);
            max_seen.fetch_max(cur, Ordering::SeqCst);
            if idx < 4 {
                let _ = tokio::time::timeout(Duration::from_secs(2), bar.wait()).await;
            } else {
                tokio::task::yield_now().await;
            }
            drop(guard);
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    assert_eq!(limiter.inflight(), 0);
    assert!(max_inflight.load(Ordering::SeqCst) <= 4);

    // 2. 429 backoff reduction and success streak reset.
    let backoff_lim = AdaptiveSlotLimiter::new(8);
    assert_eq!(backoff_lim.current_cap(), 8);
    assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
    backoff_lim.record_success(); // streak reset to 0
    assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
    assert_eq!(backoff_lim.record_rate_limit(), Some((8, 4))); // streak = 2 -> halved
    assert_eq!(backoff_lim.current_cap(), 4);
    assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
    assert_eq!(backoff_lim.record_rate_limit(), Some((4, 2))); // streak = 2 -> floor 2
    assert_eq!(backoff_lim.current_cap(), 2);
    assert_eq!(backoff_lim.record_rate_limit(), None);
    assert_eq!(backoff_lim.record_rate_limit(), None); // stays at floor 2
    assert_eq!(backoff_lim.current_cap(), 2);

    // 3. Cancellation while parked waiting for a slot returns None immediately.
    let cancel_ctrl = Arc::new(JobControl::new());
    let g1 = backoff_lim.acquire(&cancel_ctrl).await.unwrap();
    let g2 = backoff_lim.acquire(&cancel_ctrl).await.unwrap();
    assert_eq!(backoff_lim.inflight(), 2);

    let lim_wait = backoff_lim.clone();
    let ctrl_wait = cancel_ctrl.clone();
    let waiter = tokio::spawn(async move { lim_wait.acquire(&ctrl_wait).await });
    tokio::task::yield_now().await;
    cancel_ctrl.cancel();
    let waiter_res = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("cancelled waiter must wake promptly")
        .unwrap();
    assert!(waiter_res.is_none());
    drop(g1);
    drop(g2);
    assert_eq!(backoff_lim.inflight(), 0);

    // 4. Task abort (cancellation) while holding SlotGuard releases the slot.
    let fresh_ctrl = Arc::new(JobControl::new());
    let single_lim = AdaptiveSlotLimiter::new(1);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let lim_abort = single_lim.clone();
    let ctrl_abort = fresh_ctrl.clone();
    let abort_handle = tokio::spawn(async move {
        let _guard = lim_abort.acquire(&ctrl_abort).await.unwrap();
        let _ = tx.send(());
        std::future::pending::<()>().await;
    });
    rx.await.unwrap();
    assert_eq!(single_lim.inflight(), 1);
    abort_handle.abort();
    let _ = abort_handle.await;
    assert_eq!(
        single_lim.inflight(),
        0,
        "aborting a task holding SlotGuard must release the slot"
    );

    // 5. Task panic while holding SlotGuard releases the slot.
    let lim_panic = single_lim.clone();
    let ctrl_panic = fresh_ctrl.clone();
    let panic_handle = tokio::spawn(async move {
        let _guard = lim_panic.acquire(&ctrl_panic).await.unwrap();
        panic!("simulated worker panic while holding SlotGuard");
    });
    let join_err = panic_handle.await.unwrap_err();
    assert!(join_err.is_panic());
    assert_eq!(
        single_lim.inflight(),
        0,
        "panicking while holding SlotGuard must release the slot"
    );
    // Confirm a subsequent acquire succeeds immediately.
    let recovered = tokio::time::timeout(Duration::from_secs(1), single_lim.acquire(&fresh_ctrl))
        .await
        .expect("slot must be reacquirable after panic")
        .expect("acquire must succeed");
    assert_eq!(single_lim.inflight(), 1);
    drop(recovered);
    assert_eq!(single_lim.inflight(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_releases_drive_lock_for_dedupe_snapshot_and_emby_webhook() {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_full_sync_conc_test_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let webhook_target = strm_dir.join("OldMovie.strm");
    std::fs::write(&webhook_target, "/mnt/media/OldMovie.mkv").unwrap();

    let (base_url, entered, release) = spawn_barrier_http_server().await;
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.emby_webhook.callback_secret = "test_secret_123".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_full_conc", String::new());
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_full_conc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ConcDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_full_conc".into(),
            parent_id: "drv_full_conc".into(),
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
            id: "file_meta_1".into(),
            drive_id: "drv_full_conc".into(),
            parent_id: "dir_movies".into(),
            name: "Movie.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "abc123".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let task = SyncTask {
        id: "task_full_conc".into(),
        name: "FullConcTask".into(),
        enabled: true,
        drive_id: "drv_full_conc".into(),
        cloud_monitor_path: "/ConcDrive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 1,
        meta_download_cap: 1,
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
        download_missing_meta: true,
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
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = crate::api::ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(crate::api::LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::LOGIN_VERIFY_CONCURRENCY,
        )),
        metrics_handle: crate::metrics::install_prometheus_recorder().unwrap(),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        import_root: tmp_dir.clone(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::BLOCKING_FS_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = crate::api::build_router(api_state);

    // Start full sync; wait until it blocks inside the metadata download HTTP transfer.
    let entered_wait = entered.notified();
    let coord_bg = coord.clone();
    let full_sync_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync_core(
                "task_full_conc",
                SyncTriggerMode::FullTree,
                false,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                None,
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_wait)
        .await
        .expect("full sync must reach metadata transfer network call");

    // 1. Dedupe-style snapshot under `drive_locks` MUST complete promptly while full sync is mid-transfer,
    //    while `strm_dir_locks` MUST be held to serialize concurrent local disk writers on `strm_dir`.
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_none(),
        "strm_dir_locks must be held during full sync to prevent concurrent local FS races"
    );
    let dedupe_nodes = tokio::time::timeout(Duration::from_millis(200), async {
        let lock = coord.lock_for_drive("drv_full_conc");
        let _guard = lock.lock().await;
        db.list_all_drive_nodes("drv_full_conc").await.unwrap()
    })
    .await
    .expect("dedupe snapshot must acquire drive_locks immediately during full sync transfer");
    assert_eq!(dedupe_nodes.len(), 3);

    // 2. Emby `library.deleted` webhook MUST complete promptly and delete the confined STRM file.
    let webhook_payload = serde_json::json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "OldMovie",
            "Path": webhook_target.to_string_lossy().to_string()
        }
    });
    let resp = tokio::time::timeout(
        Duration::from_millis(500),
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=test_secret_123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(webhook_payload.to_string()))
                .unwrap(),
        ),
    )
    .await
    .expect("Emby delete webhook must complete promptly during full sync")
    .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        !webhook_target.exists(),
        "Emby delete webhook must delete the confined STRM file while full sync is running"
    );

    // Release the mock HTTP server barrier so full sync finishes cleanly.
    release.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(5), full_sync_handle)
        .await
        .expect("full sync must complete after barrier release")
        .unwrap()
        .unwrap();

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_serializes_on_strm_dir_lock_while_keeping_drive_lock_free() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_approve_fs_lock_test_{}",
        Uuid::new_v4().simple()
    ));
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("ToDelete.strm");
    std::fs::write(&target, "/mount/ToDelete.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let task = SyncTask {
        id: "task_appr_fs".into(),
        name: "ApprFsTask".into(),
        enabled: true,
        drive_id: "drv_appr_fs".into(),
        cloud_monitor_path: "/ApprFs/Movies".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: tmp_dir.to_string_lossy().to_string(),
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
    let batch = PendingApprovalBatch {
        id: "batch_fs_1".into(),
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "test fs lock".into(),
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();

    let c = coord.clone();
    let mut handle = tokio::spawn(async move { c.approve_pending_batch("batch_fs_1").await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut handle)
            .await
            .is_err(),
        "approve_pending_batch must wait while strm_dir_locks is held"
    );
    assert!(
        target.exists(),
        "target file must not be deleted while strm_dir_locks is held"
    );
    assert!(
        coord.lock_for_drive("drv_appr_fs").try_lock().is_ok(),
        "drive_locks must remain free while approve_pending_batch waits on strm_dir_locks"
    );

    drop(fs_guard);
    let stats = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("approve_pending_batch must finish after strm_dir_locks release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
