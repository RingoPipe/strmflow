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

#[tokio::test]
async fn test_full_tree_detects_duplicate_dir_and_file_conflicts_skip_vs_force() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
}

#[tokio::test(flavor = "current_thread")]
async fn test_full_local_sync_offloads_to_blocking_pool() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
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
}

#[tokio::test]
async fn test_task_sync_releases_drive_lock_before_slow_downstream_webhook() {
    use axum::{routing::post, Router};

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_waits_for_drive_lock() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let strm_file = strm_dir.join("Movie.strm");
    std::fs::write(&strm_file, "/mnt/media/Movie.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_approve_lock", "Drive", "dir_movies", "Movies").await;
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

    let batch = PendingApprovalBatch {
        id: "batch_lock_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "circuit breaker test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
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

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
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
        webhook_grace: Arc::new(Mutex::new(crate::api::WebhookGraceState::default())),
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
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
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
    //    and `strm_dir_locks` MUST be released during staged metadata downloads so unrelated/concurrent
    //    local operations are not stalled across network round trips.
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during full sync metadata download transfers"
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_serializes_on_strm_dir_lock_while_keeping_drive_lock_free() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("ToDelete.strm");
    std::fs::write(&target, "/mount/ToDelete.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_appr_fs", "ApprFs", "dir_appr_fs_movies", "Movies").await;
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
    let batch = PendingApprovalBatch {
        id: "batch_fs_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "test fs lock".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_run_task_full_sync_cancels_promptly_while_waiting_on_maintenance_lock() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let db = Database::open(&tmp.path().join("maint_cancel.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_mc", "proj_mc", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_mc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MaintCancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_orig".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    let task = make_test_meta_task(&drive.drive_id, &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();

    // Hold drive_maintenance_locks to simulate a competing full-tree pull on the same drive.
    let maint_lock = coord.maintenance_lock_for_drive(&drive.drive_id);
    let maint_guard = maint_lock.lock_owned().await;

    // Cancel via cancel_job while refresh_cloud_tree_first waits on maintenance_lock_for_drive.
    let c1 = coord.clone();
    let task_id_1 = task.id.clone();
    let handle_1 = tokio::spawn(async move {
        c1.run_task_full_sync(&task_id_1, SyncTriggerMode::FullTree, true, false)
            .await
    });
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "task_sync" && j.target_id == task.id)
            {
                return job.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("task_sync job should register while waiting on maintenance lock");

    coord.cancel_job(&job_id).unwrap();
    let res_1 = tokio::time::timeout(Duration::from_secs(1), handle_1)
        .await
        .expect("cancelled task_sync must abort promptly while maintenance lock is held")
        .unwrap();
    assert!(
        res_1.is_err(),
        "cancelled task_sync must return cancellation error"
    );

    // Cancel via cancel_all_active_jobs on the missing-tree auto-pull branch.
    let c2 = coord.clone();
    let task_id_2 = task.id.clone();
    let handle_2 = tokio::spawn(async move {
        c2.run_task_full_sync(&task_id_2, SyncTriggerMode::FullTree, false, false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "task_sync" && j.target_id == task.id)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("second task_sync job should register while waiting on maintenance lock");

    assert!(coord.cancel_all_active_jobs() >= 1);
    let res_2 = tokio::time::timeout(Duration::from_secs(1), handle_2)
        .await
        .expect("cancel_all_active_jobs must abort maintenance lock wait promptly")
        .unwrap();
    assert!(res_2.is_err());

    // SQLite drive state must remain untouched after aborted waits.
    let drv_after = db.get_drive(&drive.drive_id).await.unwrap().unwrap();
    assert_eq!(drv_after.start_page_token, "tok_orig");
    assert_eq!(drv_after.total_nodes, 0);
    assert!(!coord.has_active_work());

    drop(maint_guard);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_rejects_concurrent_duplicate_and_tracks_active_work() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("movie.strm");
    std::fs::write(&target, "/mnt/movie.mkv").unwrap();

    let db = Database::open(&tmp.path().join("approve_dup.db")).unwrap();
    seed_indexed_approval_drive(&db, "drv_appr_dup", "MediaDrive", "dir_dup_sub", "Movies").await;
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let task = make_test_meta_task("drv_appr_dup", &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch_dup_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "duplicate approval test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    // Park the first approval on drive_locks so the second concurrent call races while it is in flight.
    let drive_lock = coord.lock_for_drive("drv_appr_dup");
    let drive_guard = drive_lock.lock_owned().await;

    let c1 = coord.clone();
    let handle_1 = tokio::spawn(async move { c1.approve_pending_batch("batch_dup_1").await });

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "approval_execute" && j.can_cancel)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should be registered and cancellable");

    assert!(
        coord.has_active_work(),
        "active approval must be visible in SyncCoordinator::has_active_work"
    );

    let dup_err = coord
        .approve_pending_batch("batch_dup_1")
        .await
        .expect_err("second concurrent approve_pending_batch must fail with conflict error");
    assert!(
        dup_err.to_string().contains("正在执行中"),
        "unexpected conflict error: {}",
        dup_err
    );
    assert!(
        target.exists(),
        "target file must not be deleted while first approval is blocked"
    );

    drop(drive_guard);
    let stats = tokio::time::timeout(Duration::from_secs(3), handle_1)
        .await
        .expect("first approval should complete after drive_locks release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());
    assert!(db
        .get_pending_approval("batch_dup_1")
        .await
        .unwrap()
        .is_none());
    assert!(!coord.has_active_work());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_cancels_cleanly_on_strm_and_drive_locks() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target = strm_dir.join("keep_on_cancel.strm");
    std::fs::write(&target, "/mnt/keep_on_cancel.mkv").unwrap();

    let db = Database::open(&tmp.path().join("approve_cancel.db")).unwrap();
    seed_indexed_approval_drive(
        &db,
        "drv_appr_cancel",
        "MediaDrive",
        "dir_cancel_sub",
        "Movies",
    )
    .await;
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let task = make_test_meta_task("drv_appr_cancel", &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch_cancel_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cancel approval test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    // Cancel while blocked on strm_dir_locks.
    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();
    let c1 = coord.clone();
    let h1 = tokio::spawn(async move { c1.approve_pending_batch("batch_cancel_1").await });
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(j) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "approval_execute")
            {
                return j.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should register while blocked on strm_dir_locks");

    coord.cancel_job(&job_id).unwrap();
    let res1 = tokio::time::timeout(Duration::from_secs(1), h1)
        .await
        .expect("cancelled approval waiting on strm_dir_locks must exit promptly")
        .unwrap();
    assert!(res1.is_err());
    assert!(target.exists(), "cancelled approval must delete zero files");
    assert!(
        db.get_pending_approval("batch_cancel_1")
            .await
            .unwrap()
            .is_some(),
        "pending approval row must remain intact after strm_dir_locks cancellation"
    );
    assert!(!coord.has_active_work());
    drop(fs_guard);

    // Cancel via shutdown_drain while blocked on drive_locks.
    let drive_lock = coord.lock_for_drive("drv_appr_cancel");
    let drive_guard = drive_lock.lock_owned().await;
    let c2 = coord.clone();
    let h2 = tokio::spawn(async move { c2.approve_pending_batch("batch_cancel_1").await });
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "approval_execute")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("approval_execute job should register while blocked on drive_locks");

    assert!(
        coord.shutdown_drain(Duration::from_secs(2)).await,
        "shutdown_drain must cancel and drain approval waiting on drive_locks"
    );
    let res2 = tokio::time::timeout(Duration::from_secs(1), h2)
        .await
        .expect("approval cancelled by shutdown_drain must exit promptly")
        .unwrap();
    assert!(res2.is_err());
    assert!(
        target.exists(),
        "shutdown-cancelled approval must delete zero files"
    );
    assert!(
        db.get_pending_approval("batch_cancel_1")
            .await
            .unwrap()
            .is_some(),
        "pending approval row must remain intact after drive_locks cancellation"
    );
    drop(drive_guard);

    // Subsequent retry must succeed once locks are free, proving the RAII claim was released.
    let stats = coord.approve_pending_batch("batch_cancel_1").await.unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!target.exists());
    assert!(db
        .get_pending_approval("batch_cancel_1")
        .await
        .unwrap()
        .is_none());
}

#[test]
fn test_populate_folder_id_cache_keeps_first_id_and_merges_cleanly() {
    use crate::engine::full_sync_exec::PreloadedSubtree;

    let preloaded = PreloadedSubtree {
        root_folder_id: "root-id-1".to_string(),
        items: vec![
            (
                CloudNode {
                    id: "dir-first".to_string(),
                    drive_id: "drv1".to_string(),
                    parent_id: "root-id-1".to_string(),
                    name: "Season 1".to_string(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    mime_type: "application/vnd.google-apps.folder".to_string(),
                    modified_time: 0,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                "Season 1".to_string(),
            ),
            (
                CloudNode {
                    id: "dir-dup".to_string(),
                    drive_id: "drv1".to_string(),
                    parent_id: "root-id-1".to_string(),
                    name: "Season 1".to_string(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    mime_type: "application/vnd.google-apps.folder".to_string(),
                    modified_time: 0,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                "Season 1".to_string(),
            ),
            (
                CloudNode {
                    id: "file-1".to_string(),
                    drive_id: "drv1".to_string(),
                    parent_id: "dir-first".to_string(),
                    name: "ep01.mkv".to_string(),
                    is_dir: false,
                    size: 1024,
                    md5_checksum: String::new(),
                    mime_type: "video/x-matroska".to_string(),
                    modified_time: 0,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                "Season 1/ep01.mkv".to_string(),
            ),
        ],
    };

    let mut extracted: HashMap<String, Option<String>> = HashMap::new();
    SyncCoordinator::populate_folder_id_cache(&mut extracted, "/Media/Show/", &preloaded);

    assert_eq!(
        extracted.get("/Media/Show/"),
        Some(&Some("root-id-1".to_string()))
    );
    assert_eq!(
        extracted.get("/Media/Show/Season 1"),
        Some(&Some("dir-first".to_string()))
    );
    assert!(!extracted.contains_key("/Media/Show/Season 1/ep01.mkv"));

    let mut merged: HashMap<String, Option<String>> = HashMap::new();
    merged.insert(
        "/Media/Show/Season 1".to_string(),
        Some("preexisting-id".to_string()),
    );
    for (cloud_dir, folder_id) in extracted {
        merged.entry(cloud_dir).or_insert(folder_id);
    }
    assert_eq!(
        merged.get("/Media/Show/Season 1"),
        Some(&Some("preexisting-id".to_string()))
    );
    assert_eq!(
        merged.get("/Media/Show/"),
        Some(&Some("root-id-1".to_string()))
    );
}

fn parse_prometheus_counter(snapshot: &str, metric_prefix: &str) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_body_inner_records_early_error_cancelled_and_skips_dry_run() {
    let metrics_handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let tree_err_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="error"}"#;
    let local_err_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="error"}"#;
    let local_cancel_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="cancelled"}"#;

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp.path().join("full_sync_metrics.db")).unwrap();
    let cfg = db.load_config().unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_fsm", "proj-fsm", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_fsm".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FullSyncMetricsDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_fsm".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    let task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    db.upsert_task(&task).await.unwrap();

    // Early bail on total_nodes == 0 records full_tree outcome="error".
    // Unit tests run in parallel under `cargo test --lib`, so use monotonic lower-bound checks;
    // exact-equality assertions (including dry-run and non-success checks) live in
    // `tests/metrics_boundaries.rs`.
    let tree_err_before = parse_prometheus_counter(&metrics_handle.render(), tree_err_key);
    let zero_nodes_res = coord
        .run_task_full_sync_body_inner(
            task.clone(),
            cfg.clone(),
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
        .await;
    assert!(zero_nodes_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), tree_err_key) > tree_err_before);

    // Dry-run early bail still returns an error; exact non-increment is verified in isolation.
    let dry_res = coord
        .run_task_full_sync_body_inner(
            task.clone(),
            cfg.clone(),
            SyncTriggerMode::FullTree,
            true,
            DuplicateStrmPolicy::Skip,
            None,
            false,
            None,
            None,
            false,
            None,
        )
        .await;
    assert!(dry_res.is_err());

    // Early bail on missing local_mount_root records full_local outcome="error".
    let mut bad_local_task = task.clone();
    bad_local_task.local_mount_root = tmp
        .path()
        .join("missing_mount_root")
        .to_string_lossy()
        .to_string();
    let local_err_before = parse_prometheus_counter(&metrics_handle.render(), local_err_key);
    let bad_local_res = coord
        .run_task_full_sync_body_inner(
            bad_local_task,
            cfg.clone(),
            SyncTriggerMode::FullLocal,
            false,
            DuplicateStrmPolicy::Skip,
            None,
            false,
            None,
            None,
            false,
            None,
        )
        .await;
    assert!(bad_local_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), local_err_key) > local_err_before);

    // Cancelled run with no errors records outcome="cancelled".
    let ctrl = Arc::new(crate::job_control::JobControl::new());
    ctrl.cancel();
    let cancel_before = parse_prometheus_counter(&metrics_handle.render(), local_cancel_key);
    let _ = coord
        .run_task_full_sync_body_inner(
            task,
            cfg,
            SyncTriggerMode::FullLocal,
            false,
            DuplicateStrmPolicy::Skip,
            None,
            false,
            Some(("job_cancel_metric".into(), ctrl)),
            None,
            true,
            None,
        )
        .await;
    assert!(parse_prometheus_counter(&metrics_handle.render(), local_cancel_key) > cancel_before);

    // Outer full-sync boundary early failure (missing task) records outcome="error".
    let outer_err_before = parse_prometheus_counter(&metrics_handle.render(), tree_err_key);
    let missing_outer = coord
        .run_task_full_sync("missing_task_id", SyncTriggerMode::FullTree, false, false)
        .await;
    assert!(missing_outer.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), tree_err_key) > outer_err_before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_dry_run_skips_strm_dir_locks() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_dry.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_full_dry");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let acc = make_test_sa_account("acc_full_dry", "proj-dry", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_full_dry".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FullDryDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_full_dry".into(),
                parent_id: "drv_full_dry".into(),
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
                id: "vid_1".into(),
                drive_id: "drv_full_dry".into(),
                parent_id: "dir_movies".into(),
                name: "Preview.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_prev".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_full_dry", &strm_dir, &mount_dir);
    task.id = "task_full_dry".into();
    task.cloud_monitor_path = "/FullDryDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = false;
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Hold `strm_dir_locks` for the task's output directory.
    let _fs_guard = coord
        .try_lock_strm_dir(&strm_dir)
        .expect("must lock strm_dir");

    let stats = tokio::time::timeout(
        Duration::from_secs(3),
        coord.run_task_full_sync("task_full_dry", SyncTriggerMode::FullTree, false, true),
    )
    .await
    .expect("full sync dry_run must complete immediately while strm_dir_locks is held")
    .unwrap();

    assert!(stats.dry_run);
    assert_eq!(stats.strm_created, 1);
    assert!(!strm_dir.join("Preview.strm").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_unlocked_staged_download_and_upload_phases() {
    use axum::{
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct TransferBarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
        up_entered_tx: tokio::sync::watch::Sender<bool>,
        up_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let (up_entered_tx, mut up_entered_rx) = tokio::sync::watch::channel(false);
    let (up_release_tx, up_release_rx) = tokio::sync::watch::channel(false);

    let state = TransferBarrierState {
        dl_entered_tx,
        dl_release_rx,
        up_entered_tx,
        up_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_unlocked.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_unlocked");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed MovieB.nfo locally with newer mtime so full sync queues an overwrite upload.
    std::fs::write(strm_dir.join("MovieB.nfo"), "<local_newer/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_ul", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_dl_nfo",
            get(|State(st): State<TransferBarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<downloaded_nfo/>"
            }),
        )
        .route(
            "/upload/drive/v3/files/file_up_nfo",
            patch(|State(st): State<TransferBarrierState>| async move {
                let _ = st.up_entered_tx.send(true);
                let mut release_rx = st.up_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                Json(json!({
                    "id": "file_up_nfo",
                    "name": "MovieB.nfo",
                    "parents": ["dir_movies"],
                    "mimeType": "text/xml",
                    "size": "14",
                    "md5Checksum": "uploaded_md5_b",
                    "modifiedTime": "2026-01-03T00:00:00Z"
                }))
            }),
        )
        .with_state(state.clone());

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

    let acc = make_test_sa_account_with_token_uri("acc_ul", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_full_ul".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UlDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_full_ul".into(),
                parent_id: "drv_full_ul".into(),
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
                id: "file_dl_nfo".into(),
                drive_id: "drv_full_ul".into(),
                parent_id: "dir_movies".into(),
                name: "MovieA.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 17,
                md5_checksum: "md5_dl_a".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_up_nfo".into(),
                drive_id: "drv_full_ul".into(),
                parent_id: "dir_movies".into(),
                name: "MovieB.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: "old_cloud_md5_b".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_full_ul", &strm_dir, &mount_dir);
    task.id = "task_full_ul".into();
    task.cloud_monitor_path = "/UlDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.num_threads = 1;
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_full_ul", SyncTriggerMode::FullTree, false, false)
            .await
    });

    // During deferred metadata download phase, `strm_dir_locks` must be released.
    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach deferred metadata download phase")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "try_lock_strm_dir must succeed during full sync deferred metadata download"
    );
    let _ = dl_release_tx.send(true);

    // During deferred metadata upload phase, `strm_dir_locks` must also be released.
    tokio::time::timeout(Duration::from_secs(5), up_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach deferred metadata upload phase")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "try_lock_strm_dir must succeed during full sync deferred metadata upload"
    );
    let _ = up_release_tx.send(true);

    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must finish after transfer barriers release")
        .unwrap()
        .unwrap();

    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_uploaded, 1);
    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("MovieA.nfo")).unwrap(),
        "<downloaded_nfo/>"
    );

    // Staging directory must be completely cleaned up.
    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(".strmflow_stage_")
    });
    assert!(
        !leftover_stage,
        "per-run metadata staging directory must be removed after full sync"
    );

    // Uploaded metadata node must be committed to SQLite.
    let nodes = db.list_all_drive_nodes("drv_full_ul").await.unwrap();
    let up_node = nodes.iter().find(|n| n.id == "file_up_nfo").unwrap();
    assert_eq!(up_node.md5_checksum, "uploaded_md5_b");
}

#[tokio::test]
async fn test_full_sync_circuit_breaker_records_prometheus_metric() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let parse_cb = |snap: &str, mode: &str, reason: &str| -> f64 {
        snap.lines()
            .find_map(|line| {
                if !line.starts_with("strmflow_circuit_breaker_triggers_total{") {
                    return None;
                }
                let (head, val) = line.rsplit_once(' ')?;
                if head.contains(&format!(r#"mode="{}""#, mode))
                    && head.contains(&format!(r#"reason="{}""#, reason))
                {
                    val.parse::<f64>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0.0)
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    for i in 0..3 {
        std::fs::write(strm_dir.join(format!("ep{}.strm", i)), "/media/ep.mkv").unwrap();
    }

    let db = Database::open(&tmp.path().join("cb_full_sync.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_cb_fs", "proj_cb_fs", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_cb_fs".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CbFullSyncDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 1,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "root_cb_fs".into(),
            drive_id: "drv_cb_fs".into(),
            parent_id: "drv_cb_fs".into(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            is_dir: true,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }],
    )
    .await
    .unwrap();

    let task = SyncTask {
        id: "task_cb_fs".into(),
        name: "CbFullSyncTask".into(),
        enabled: true,
        drive_id: "drv_cb_fs".into(),
        cloud_monitor_path: "/CbFullSyncDrive/Shows".into(),
        cloud_monitor_folder_id: "root_cb_fs".into(),
        local_mount_root: tmp.path().to_string_lossy().to_string(),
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
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let before = parse_cb(&handle.render(), "full_sync", "count");
    let stats = coord
        .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
            task_id: "task_cb_fs",
            mode: SyncTriggerMode::FullTree,
            refresh_cloud_tree_first: false,
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            mode_override: Some("TreeRebuildReconcile"),
            skip_empty_history: false,
        })
        .await
        .unwrap();
    assert!(stats.circuit_breaker_triggered);

    let snap = handle.render();
    assert!(snap.contains("# TYPE strmflow_circuit_breaker_triggers_total counter"));
    let after = parse_cb(&snap, "full_sync", "count");
    assert!(
        after - before >= 1.0,
        "expected full_sync count breaker counter to increment (before={}, after={})",
        before,
        after
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_full_sync_circuit_breaker_preserves_local_metadata_and_approval_deletes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fs_meta_cb.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("Show");
    std::fs::create_dir_all(&show_dir).unwrap();
    let stale1 = show_dir.join("stale1.strm");
    let stale2 = show_dir.join("stale2.strm");
    let nfo = show_dir.join("stale1.nfo");
    let poster = show_dir.join("poster.jpg");
    let sub = show_dir.join("stale1.zh.srt");
    std::fs::write(&stale1, "/mnt/Show/stale1.mkv").unwrap();
    std::fs::write(&stale2, "/mnt/Show/stale2.mkv").unwrap();
    std::fs::write(&nfo, "<movie/>").unwrap();
    std::fs::write(&poster, b"poster-data").unwrap();
    std::fs::write(&sub, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

    let acc = make_test_sa_account("acc_fs_meta_cb", "proj_fs_meta_cb", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_fs_meta_cb".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FsMetaCbDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 1,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "root_fs_meta_cb".into(),
            drive_id: "drv_fs_meta_cb".into(),
            parent_id: "drv_fs_meta_cb".into(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }],
    )
    .await
    .unwrap();

    let task = SyncTask {
        id: "task_fs_meta_cb".into(),
        name: "FsMetaCbTask".into(),
        enabled: true,
        drive_id: "drv_fs_meta_cb".into(),
        cloud_monitor_path: "/FsMetaCbDrive/Shows".into(),
        cloud_monitor_folder_id: "root_fs_meta_cb".into(),
        local_mount_root: tmp.path().to_string_lossy().to_string(),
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
        meta_exts: ".nfo;.jpg;.srt".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::DeleteLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: true,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let stats = coord
        .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
            task_id: "task_fs_meta_cb",
            mode: SyncTriggerMode::FullTree,
            refresh_cloud_tree_first: false,
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            mode_override: Some("TreeRebuildReconcile"),
            skip_empty_history: false,
        })
        .await
        .unwrap();

    assert!(stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 0);
    assert_eq!(stats.meta_deleted_or_gc, 0);
    assert!(stale1.exists());
    assert!(stale2.exists());
    assert!(
        nfo.exists(),
        "local .nfo must be preserved when breaker triggers"
    );
    assert!(
        poster.exists(),
        "local artwork must be preserved when breaker triggers"
    );
    assert!(
        sub.exists(),
        "local subtitle must be preserved when breaker triggers"
    );

    let batch_id = stats
        .pending_approval_id
        .expect("pending approval id must be set");
    let batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("pending approval batch must exist");
    assert_eq!(batch.delete_strm_paths.len(), 2);
    assert_eq!(batch.delete_meta_paths.len(), 3);
    assert!(batch
        .delete_meta_paths
        .contains(&nfo.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&poster.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&sub.to_string_lossy().to_string()));

    let approved = coord.approve_pending_batch(&batch_id).await.unwrap();
    assert_eq!(approved.strm_deleted, 2);
    assert_eq!(approved.meta_deleted_or_gc, 3);
    assert!(!stale1.exists());
    assert!(!stale2.exists());
    assert!(!nfo.exists());
    assert!(!poster.exists());
    assert!(!sub.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_confines_meta_paths_and_deserializes_legacy_batch() {
    let legacy_json = serde_json::json!({
        "id": "legacy-1",
        "task_id": "t1",
        "task_name": "Legacy",
        "created_at": Utc::now().to_rfc3339(),
        "reason": "legacy",
        "delete_strm_paths": ["/tmp/a.strm"],
        "delete_folder_paths": []
    });
    let legacy_batch: PendingApprovalBatch = serde_json::from_value(legacy_json)
        .expect("legacy batch without delete_meta_paths must deserialize");
    assert!(legacy_batch.delete_meta_paths.is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_meta_confine.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    let folder_dir = strm_dir.join("OldShow");
    std::fs::create_dir_all(&folder_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let strm_file = strm_dir.join("Movie.strm");
    let folder_strm = folder_dir.join("Ep01.strm");
    let confined_meta = strm_dir.join("Movie.nfo");
    let outside_meta = outside_dir.join("secret.nfo");
    std::fs::write(&strm_file, "/mnt/Movie.mkv").unwrap();
    std::fs::write(&folder_strm, "/mnt/OldShow/Ep01.mkv").unwrap();
    std::fs::write(&confined_meta, "<movie/>").unwrap();
    std::fs::write(&outside_meta, "<secret/>").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, tmp.path());
    task.id = "t_confine".into();
    task.name = "ConfineTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_meta_confine".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "approval meta confinement test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![folder_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![
            confined_meta.to_string_lossy().to_string(),
            outside_meta.to_string_lossy().to_string(),
        ],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert_eq!(stats.meta_deleted_or_gc, 1);
    assert!(!strm_file.exists());
    assert!(!folder_dir.exists());
    assert!(!confined_meta.exists());
    assert!(
        outside_meta.exists(),
        "out-of-root metadata path must never be deleted by approve_pending_batch"
    );

    coord.shutdown_log_writer().await;
}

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
            .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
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
            .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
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
            .run_task_full_sync_locked(super::super::full_sync::FullSyncLockedReq {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_stage_dir_guard_drop_removes_dir_via_spawn_blocking() {
    let tmp = tempfile::TempDir::new().unwrap();
    let stage_dir = tmp.path().join(".strmflow_stage_drop_test");
    std::fs::create_dir_all(stage_dir.join("nested")).unwrap();
    std::fs::write(stage_dir.join("nested").join("file.stage"), b"payload").unwrap();

    let guard = super::super::full_sync::StageDirGuard::new(stage_dir.clone());
    drop(guard);

    tokio::time::timeout(Duration::from_secs(2), async {
        while stage_dir.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("StageDirGuard::drop must remove staging directory via spawn_blocking");
    assert!(!stage_dir.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_spawn_approve_oversized_meta_background_and_graceful_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(mount_dir.join("big1.mka"), b"audio-track-1").unwrap();
    std::fs::write(mount_dir.join("big2.mka"), b"audio-track-2").unwrap();

    let db = Database::open(&tmp.path().join("bg_approval.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx)
    .with_shutdown_tx(shutdown_tx.clone());

    let mut task = make_test_meta_task("drv_bg_appr", &strm_dir, &mount_dir);
    task.id = "task_bg_appr".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let make_batch = |id: &str| PendingApprovalBatch {
        id: id.into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized meta batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            PendingOversizedMetaItem {
                item_key: "big1.mka".into(),
                drive_id: task.drive_id.clone(),
                file_id: "f1".into(),
                rel_path: "big1.mka".into(),
                full_cloud_path: "/big1.mka".into(),
                dst_path: strm_dir.join("big1.mka").to_string_lossy().to_string(),
                local_mount_root: mount_dir.to_string_lossy().to_string(),
                use_local_mount: true,
                file_size: 200 * 1024 * 1024,
                limit_mb: 100,
            },
            PendingOversizedMetaItem {
                item_key: "big2.mka".into(),
                drive_id: task.drive_id.clone(),
                file_id: "f2".into(),
                rel_path: "big2.mka".into(),
                full_cloud_path: "/big2.mka".into(),
                dst_path: strm_dir.join("big2.mka").to_string_lossy().to_string(),
                local_mount_root: mount_dir.to_string_lossy().to_string(),
                use_local_mount: true,
                file_size: 300 * 1024 * 1024,
                limit_mb: 100,
            },
        ],
    };

    // Hold strm_dir_locks so the background job parks right before moving staged files,
    // allowing us to verify duplicate-claim rejection and active job registration.
    let fs_guard = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_dir), None)
        .await
        .unwrap();
    let batch1 = make_batch("batch_bg_ok");
    db.save_pending_approval(&batch1).await.unwrap();

    let start_resp = coord
        .spawn_approve_pending_batch_with_selection(&batch1.id, Some(vec!["big1.mka".into()]))
        .await
        .expect("background approval should start immediately");
    assert!(start_resp.started);
    assert!(!start_resp.job_id.is_empty());

    let dup_err = coord
        .spawn_approve_pending_batch_with_selection(&batch1.id, Some(vec!["big1.mka".into()]))
        .await
        .expect_err("duplicate concurrent background approval must fail");
    assert!(dup_err
        .downcast_ref::<super::super::ApprovalBatchInFlightError>()
        .is_some());

    drop(fs_guard);
    assert!(coord.drain_background_tasks(Duration::from_secs(5)).await);

    assert_eq!(
        std::fs::read_to_string(strm_dir.join("big1.mka")).unwrap(),
        "audio-track-1"
    );
    assert!(!strm_dir.join("big2.mka").exists());
    assert!(db.get_pending_approval(&batch1.id).await.unwrap().is_none());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("big2.mka"),
        Some(&(300 * 1024 * 1024))
    );

    // Park a second background approval on strm_dir_locks and verify graceful shutdown
    // cancels and drains it cleanly without leaking .strmflow_stage_* directories.
    let fs_guard_2 = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_dir), None)
        .await
        .unwrap();
    let batch2 = make_batch("batch_bg_shutdown");
    db.save_pending_approval(&batch2).await.unwrap();

    let start_resp_2 = coord
        .spawn_approve_pending_batch_with_selection(&batch2.id, Some(vec!["big2.mka".into()]))
        .await
        .expect("second background approval should start");
    assert!(start_resp_2.started);

    let _ = shutdown_tx.send(true);
    assert!(
        coord.shutdown_drain(Duration::from_secs(3)).await,
        "shutdown_drain must cancel and drain active approval job"
    );
    assert!(
        coord.drain_background_tasks(Duration::from_secs(3)).await,
        "drain_background_tasks must complete cleanly"
    );
    drop(fs_guard_2);

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let leaked = std::fs::read_dir(&strm_dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(super::super::full_sync::META_STAGE_DIR_PREFIX)
                });
            if !leaked {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("zero .strmflow_stage_* directories should remain after shutdown");

    assert!(
        db.get_pending_approval(&batch2.id).await.unwrap().is_some(),
        "cancelled approval batch must remain pending in database"
    );
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_full_sync_and_incremental_share_sqlite_delete_ledger_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("shared_budget.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Create 1 surviving STRM plus 16 local STRMs (10 for incremental delete, 6 for full-sync orphan cleanup)
    std::fs::write(
        show_dir.join("Keep01.strm"),
        "/mnt/SharedDrive/Movies/ShowA/Keep01.mkv",
    )
    .unwrap();
    for i in 1..=16 {
        std::fs::write(
            show_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/SharedDrive/Movies/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_shared", "proj-shared", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_shared".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "SharedDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_shared".into(),
                parent_id: "drv_shared".into(),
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
                id: "dir_show".into(),
                drive_id: "drv_shared".into(),
                parent_id: "dir_movies".into(),
                name: "ShowA".into(),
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
                id: "f_keep".into(),
                drive_id: "drv_shared".into(),
                parent_id: "dir_show".into(),
                name: "Keep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "md5_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_shared", &strm_dir, &mount_dir);
    task.id = "task_shared".into();
    task.cloud_monitor_path = "/SharedDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.strm_mode = StrmMode::Local;
    task.local_mount_root = "/mnt".into();
    task.download_missing_meta = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 15;
    task.max_delete_ratio = 0.99;
    db.upsert_task(&task).await.unwrap();

    // Incremental sync deletes 10 STRMs and records 10 in SQLite task_delete_events
    let inc_changes: Vec<ResolvedCloudChange> = (1..=10)
        .map(|i| ResolvedCloudChange {
            file_id: format!("ep_{}", i),
            is_dir: false,
            old_path: Some(format!("/SharedDrive/Movies/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: "dir_show".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();
    let (inc_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &inc_changes,
            &StagedTreeOverlay::default(),
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(!inc_stats.circuit_breaker_triggered);
    assert_eq!(inc_stats.strm_deleted, 10);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Full sync encounters 6 remaining orphan STRMs; 10 + 6 = 16 > 15 must trigger full-sync breaker
    let full_stats = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert!(
        full_stats.circuit_breaker_triggered,
        "full sync orphan cleanup must combine SQLite 15-minute ledger with current orphans"
    );
    assert_eq!(full_stats.strm_deleted, 0);
    assert!(show_dir.join("Ep11.strm").exists());
    assert!(show_dir.join("Ep16.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Raise threshold so full sync deletes the 6 orphans and records them into the shared SQLite ledger
    task.max_delete_count = 20;
    db.upsert_task(&task).await.unwrap();
    let full_stats_ok = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert!(!full_stats_ok.circuit_breaker_triggered);
    assert_eq!(full_stats_ok.strm_deleted, 6);
    assert!(!show_dir.join("Ep11.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 16);

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_when_task_missing_or_roots_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_fail_closed.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    let strm_file = strm_dir.join("Movie.strm");
    let folder_strm = show_dir.join("Ep01.strm");
    std::fs::write(&strm_file, "/mnt/Movie.mkv").unwrap();
    std::fs::write(&folder_strm, "/mnt/ShowA/Ep01.mkv").unwrap();

    let missing_task_batch = PendingApprovalBatch {
        id: "batch_missing_task".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "nonexistent_task".into(),
        task_name: "DeletedTask".into(),
        created_at: Utc::now(),
        reason: "orphan batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![show_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&missing_task_batch).await.unwrap();

    let err = coord
        .approve_pending_batch(&missing_task_batch.id)
        .await
        .expect_err("approve_pending_batch must fail closed when task is missing");
    assert!(
        err.to_string().contains("不存在"),
        "unexpected error for missing task: {}",
        err
    );
    assert!(strm_file.exists(), "missing task must not delete STRM file");
    assert!(
        folder_strm.exists(),
        "missing task must not delete folder subtree"
    );
    assert!(db
        .get_pending_approval(&missing_task_batch.id)
        .await
        .unwrap()
        .is_some());

    let spawn_err = coord
        .spawn_approve_pending_batch_with_selection(&missing_task_batch.id, None)
        .await
        .expect_err("spawn_approve_pending_batch_with_selection must also fail closed");
    assert!(spawn_err.to_string().contains("不存在"));

    let mut empty_roots_task = make_test_meta_task("", &strm_dir, tmp.path());
    empty_roots_task.id = "task_empty_roots".into();
    empty_roots_task.name = "EmptyRootsTask".into();
    empty_roots_task.strm_output_dir.clear();
    empty_roots_task.folder_mappings.clear();
    db.upsert_task(&empty_roots_task).await.unwrap();

    let empty_roots_batch = PendingApprovalBatch {
        id: "batch_empty_roots".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: empty_roots_task.id.clone(),
        task_name: empty_roots_task.name.clone(),
        created_at: Utc::now(),
        reason: "empty roots batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![show_dir.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&empty_roots_batch).await.unwrap();

    let err_empty = coord
        .approve_pending_batch(&empty_roots_batch.id)
        .await
        .expect_err("approve_pending_batch must fail closed when effective_roots is empty");
    assert!(
        err_empty.to_string().contains("STRM 输出目录"),
        "unexpected error for empty roots: {}",
        err_empty
    );
    assert!(strm_file.exists());
    assert!(folder_strm.exists());
    assert!(db
        .get_pending_approval(&empty_roots_batch.id)
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_on_unhealthy_mount_check() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_mount_guard.db")).unwrap();
    let missing_sign_file = tmp.path().join("missing_mount_marker.txt");

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.mount_checks.push(CloudStatusRule {
        id: "mc_fail".into(),
        name: "BrokenMount".into(),
        enabled: true,
        sign_file: missing_sign_file.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let strm_file = strm_dir.join("Protected.strm");
    std::fs::write(&strm_file, "/mnt/Protected.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, tmp.path());
    task.id = "task_mount_guard".into();
    task.name = "MountGuardTask".into();
    task.mount_check_group_id = "mc_fail".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_mount_guard".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "mount drop breaker".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let err = coord
        .approve_pending_batch(&batch.id)
        .await
        .expect_err("unhealthy mount check must block approval execution");
    assert!(
        err.to_string().contains("掉盘检测"),
        "unexpected mount guard error: {}",
        err
    );
    assert!(
        strm_file.exists(),
        "local STRM file must remain untouched when mount check fails"
    );
    assert!(
        db.get_pending_approval(&batch.id).await.unwrap().is_some(),
        "pending approval row must remain intact when mount check fails"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_skips_restored_items_from_cloud_index() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_cloud_reverify.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let drive = DriveRecord {
        drive_id: "drv_reverify".into(),
        account_id: "acc_reverify".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ReverifyDrive".into(),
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

    let nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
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
            id: "vid_restored".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_movies".into(),
            name: "RestoredMovie.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: "md5_restored".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_restored_show".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_movies".into(),
            name: "RestoredShow".into(),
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
            id: "vid_show_ep1".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_restored_show".into(),
            name: "Ep01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 50 * 1024 * 1024,
            md5_checksum: "md5_ep1".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let strm_dir = tmp.path().join("strm");
    let restored_show_dir = strm_dir.join("RestoredShow");
    let absent_show_dir = strm_dir.join("AbsentShow");
    std::fs::create_dir_all(&restored_show_dir).unwrap();
    std::fs::create_dir_all(&absent_show_dir).unwrap();

    let restored_strm = strm_dir.join("RestoredMovie.strm");
    let absent_strm = strm_dir.join("AbsentMovie.strm");
    let restored_show_ep = restored_show_dir.join("Ep01.strm");
    let absent_show_ep = absent_show_dir.join("OldEp.strm");
    std::fs::write(&restored_strm, "/mnt/RestoredMovie.mkv").unwrap();
    std::fs::write(&absent_strm, "/mnt/AbsentMovie.mkv").unwrap();
    std::fs::write(&restored_show_ep, "/mnt/RestoredShow/Ep01.mkv").unwrap();
    std::fs::write(&absent_show_ep, "/mnt/AbsentShow/OldEp.mkv").unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, tmp.path());
    task.id = "task_cloud_reverify".into();
    task.name = "CloudReverifyTask".into();
    task.cloud_monitor_path = "/ReverifyDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_cloud_reverify".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "stale breaker batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            restored_strm.to_string_lossy().to_string(),
            absent_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![
            restored_show_dir.to_string_lossy().to_string(),
            absent_show_dir.to_string_lossy().to_string(),
        ],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert!(
        restored_strm.exists(),
        "restored cloud STRM must not be deleted"
    );
    assert!(
        restored_show_ep.exists(),
        "folder with restored cloud media must not be deleted"
    );
    assert!(
        !absent_strm.exists(),
        "genuinely absent STRM must be deleted"
    );
    assert!(
        !absent_show_dir.exists(),
        "genuinely absent folder must be deleted"
    );
    assert!(
        stats
            .sample_actions
            .iter()
            .any(|a| a.contains("跳过已恢复 STRM") && a.contains("RestoredMovie.strm")),
        "sample_actions must log skipped STRM: {:?}",
        stats.sample_actions
    );
    assert!(
        stats
            .sample_actions
            .iter()
            .any(|a| a.contains("跳过已恢复目录") && a.contains("RestoredShow")),
        "sample_actions must log skipped folder: {:?}",
        stats.sample_actions
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_skips_restored_items_from_local_mount() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_local_reverify.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(mount_dir.join("RestoredDir")).unwrap();
    std::fs::write(mount_dir.join("RestoredLocal.mkv"), b"video").unwrap();
    std::fs::write(mount_dir.join("RestoredDir").join("Ep01.mkv"), b"video").unwrap();

    let restored_dir_strm = strm_dir.join("RestoredDir");
    let absent_dir_strm = strm_dir.join("AbsentDir");
    std::fs::create_dir_all(&restored_dir_strm).unwrap();
    std::fs::create_dir_all(&absent_dir_strm).unwrap();

    let restored_strm = strm_dir.join("RestoredLocal.strm");
    let absent_strm = strm_dir.join("AbsentLocal.strm");
    let restored_ep = restored_dir_strm.join("Ep01.strm");
    let absent_ep = absent_dir_strm.join("Old.strm");
    std::fs::write(&restored_strm, "/mnt/RestoredLocal.mkv").unwrap();
    std::fs::write(&absent_strm, "/mnt/AbsentLocal.mkv").unwrap();
    std::fs::write(&restored_ep, "/mnt/RestoredDir/Ep01.mkv").unwrap();
    std::fs::write(&absent_ep, "/mnt/AbsentDir/Old.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_local_reverify".into();
    task.name = "LocalReverifyTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_local_reverify".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "local mount stale batch".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            restored_strm.to_string_lossy().to_string(),
            absent_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![
            restored_dir_strm.to_string_lossy().to_string(),
            absent_dir_strm.to_string_lossy().to_string(),
        ],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert!(restored_strm.exists());
    assert!(restored_ep.exists());
    assert!(!absent_strm.exists());
    assert!(!absent_dir_strm.exists());
    assert!(stats
        .sample_actions
        .iter()
        .any(|a| a.contains("跳过已恢复 STRM") && a.contains("RestoredLocal.strm")));
    assert!(stats
        .sample_actions
        .iter()
        .any(|a| a.contains("跳过已恢复目录") && a.contains("RestoredDir")));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_confines_strm_paths_to_effective_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_strm_confine.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let confined_strm = strm_dir.join("Allowed.strm");
    let outside_strm = outside_dir.join("Outside.strm");
    let traversal_target = outside_dir.join("Traversal.strm");
    std::fs::write(&confined_strm, "/mnt/Allowed.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/Outside.mkv").unwrap();
    std::fs::write(&traversal_target, "/mnt/Traversal.mkv").unwrap();

    let traversal_path = strm_dir.join("..").join("outside").join("Traversal.strm");

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_strm_confine".into();
    task.name = "StrmConfineTask".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_strm_confine".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "strm confinement test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![
            confined_strm.to_string_lossy().to_string(),
            outside_strm.to_string_lossy().to_string(),
            traversal_path.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!confined_strm.exists());
    assert!(
        outside_strm.exists(),
        "out-of-root STRM path must never be deleted"
    );
    assert!(
        traversal_target.exists(),
        "dot-dot traversal STRM path escaping root must never be deleted"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_uses_direct_folder_delete_fastpath_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_fastpath_flag.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let folder_no_fastpath = strm_dir.join("ShowSlow");
    let folder_with_fastpath = strm_dir.join("ShowFast");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&folder_no_fastpath).unwrap();
    std::fs::create_dir_all(&folder_with_fastpath).unwrap();
    std::fs::write(
        folder_no_fastpath.join("Ep01.strm"),
        "/mnt/ShowSlow/Ep01.mkv",
    )
    .unwrap();
    std::fs::write(
        folder_with_fastpath.join("Ep01.strm"),
        "/mnt/ShowFast/Ep01.mkv",
    )
    .unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_fastpath_flag".into();
    task.name = "FastpathFlagTask".into();
    task.clean_empty_folders = true;
    task.direct_folder_delete_fastpath = false;
    db.upsert_task(&task).await.unwrap();

    let batch_slow = PendingApprovalBatch {
        id: "batch_fastpath_off".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "fastpath disabled".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![folder_no_fastpath.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_slow).await.unwrap();

    let stats_slow = coord.approve_pending_batch(&batch_slow.id).await.unwrap();
    assert_eq!(stats_slow.strm_deleted, 1);
    assert_eq!(
        stats_slow.folders_fast_deleted, 0,
        "direct fastpath must not run when task.direct_folder_delete_fastpath is false"
    );

    task.clean_empty_folders = false;
    task.direct_folder_delete_fastpath = true;
    db.upsert_task(&task).await.unwrap();

    let batch_fast = PendingApprovalBatch {
        id: "batch_fastpath_on".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "fastpath enabled".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![folder_with_fastpath.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_fast).await.unwrap();

    let stats_fast = coord.approve_pending_batch(&batch_fast.id).await.unwrap();
    assert_eq!(stats_fast.strm_deleted, 1);
    assert_eq!(
        stats_fast.folders_fast_deleted, 1,
        "direct fastpath must run when task.direct_folder_delete_fastpath is true"
    );
    assert!(!folder_with_fastpath.exists());

    coord.shutdown_log_writer().await;
}

fn make_test_drive_record(drive_id: &str, drive_name: &str, token: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: "acc_appr_helper".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: token.to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    }
}

async fn seed_indexed_approval_drive(
    db: &Database,
    drive_id: &str,
    drive_name: &str,
    folder_id: &str,
    folder_name: &str,
) {
    let drive = make_test_drive_record(drive_id, drive_name, "tok_appr");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: folder_id.to_string(),
            drive_id: drive_id.to_string(),
            parent_id: drive_id.to_string(),
            name: folder_name.to_string(),
            mime_type: "application/vnd.google-apps.folder".to_string(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token(drive_id, "tok_appr")
        .await
        .unwrap();
}

#[tokio::test]
async fn test_approve_pending_batch_emby_delete_bypasses_live_snapshot_but_keeps_confinement() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_emby.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let drive = make_test_drive_record("drv_emby_appr", "MediaDrive", "tok_emby");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "fld_emby_movies".into(),
                drive_id: "drv_emby_appr".into(),
                parent_id: "drv_emby_appr".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_still_on_cloud".into(),
                drive_id: "drv_emby_appr".into(),
                parent_id: "fld_emby_movies".into(),
                name: "StillOnCloud.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 5_000_000,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token("drv_emby_appr", "tok_emby")
        .await
        .unwrap();

    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let confined_strm = strm_dir.join("StillOnCloud.strm");
    let outside_strm = outside_dir.join("Outside.strm");
    std::fs::write(&confined_strm, "/mnt/StillOnCloud.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/Outside.mkv").unwrap();

    let mut task = make_test_meta_task("drv_emby_appr", &strm_dir, tmp.path());
    task.id = "task_emby_appr".into();
    task.name = "EmbyApprTask".into();
    task.cloud_monitor_path = "/MediaDrive/Movies".into();
    task.enable_paired_orphan_gc = false;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_emby_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: format!(
            "{}超过单次删除上限",
            crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX
        ),
        breaker_meta: None,
        delete_strm_paths: vec![
            confined_strm.to_string_lossy().to_string(),
            outside_strm.to_string_lossy().to_string(),
        ],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(
        stats.strm_deleted, 1,
        "Emby delete approval must delete confined STRM even when source media still exists on cloud"
    );
    assert!(!confined_strm.exists());
    assert!(
        outside_strm.exists(),
        "Emby delete approval must still enforce STRM root confinement"
    );
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_fails_closed_on_cloud_and_local_snapshot_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_snapshot_gaps.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let target_strm = strm_dir.join("KeepMe.strm");
    std::fs::write(&target_strm, "/mnt/KeepMe.mkv").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Unindexed cloud drive (total_nodes == 0) must fail closed.
    let empty_drive = make_test_drive_record("drv_empty_tree", "EmptyDrive", "tok_empty");
    db.upsert_drive(&empty_drive).await.unwrap();
    let mut cloud_task = make_test_meta_task("drv_empty_tree", &strm_dir, tmp.path());
    cloud_task.id = "task_empty_tree".into();
    cloud_task.cloud_monitor_path = "/EmptyDrive/Movies".into();
    db.upsert_task(&cloud_task).await.unwrap();
    let batch_empty_tree = PendingApprovalBatch {
        id: "batch_empty_tree".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: cloud_task.id.clone(),
        task_name: cloud_task.name.clone(),
        created_at: Utc::now(),
        reason: "unindexed drive".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_empty_tree).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_empty_tree.id)
        .await
        .is_err());
    assert!(target_strm.exists());
    assert!(db
        .get_pending_approval(&batch_empty_tree.id)
        .await
        .unwrap()
        .is_some());

    // Indexed drive with missing mapping folder path must fail closed.
    seed_indexed_approval_drive(&db, "drv_missing_root", "HasTree", "fld_other", "Other").await;
    let mut missing_root_task = make_test_meta_task("drv_missing_root", &strm_dir, tmp.path());
    missing_root_task.id = "task_missing_root".into();
    missing_root_task.cloud_monitor_path = "/HasTree/NonExistent".into();
    db.upsert_task(&missing_root_task).await.unwrap();
    let batch_missing_root = PendingApprovalBatch {
        id: "batch_missing_root".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: missing_root_task.id.clone(),
        task_name: missing_root_task.name.clone(),
        created_at: Utc::now(),
        reason: "missing root".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_missing_root).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_missing_root.id)
        .await
        .is_err());
    assert!(target_strm.exists());

    // Local mode with empty local_mount_root must fail closed.
    let mut empty_mount_task = make_test_meta_task("", &strm_dir, Path::new(""));
    empty_mount_task.id = "task_empty_mount".into();
    empty_mount_task.local_mount_root = String::new();
    db.upsert_task(&empty_mount_task).await.unwrap();
    let batch_empty_mount = PendingApprovalBatch {
        id: "batch_empty_mount".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: empty_mount_task.id.clone(),
        task_name: empty_mount_task.name.clone(),
        created_at: Utc::now(),
        reason: "empty local mount".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_empty_mount).await.unwrap();
    assert!(coord
        .approve_pending_batch(&batch_empty_mount.id)
        .await
        .is_err());
    assert!(target_strm.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_approve_pending_batch_fails_closed_when_task_roots_change_during_lock_wait() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_toctou.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let strm_dir_a = tmp.path().join("strm_a");
    let strm_dir_b = tmp.path().join("strm_b");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir_a).unwrap();
    std::fs::create_dir_all(&strm_dir_b).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let target = strm_dir_a.join("Toctou.strm");
    std::fs::write(&target, "/mnt/Toctou.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir_a, &mount_dir);
    task.id = "task_toctou".into();
    task.name = "ToctouTask".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_toctou".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "toctou test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![target.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let fs_guard = coord
        .lock_for_strm_dir_cancellable(&strm_dir_a, None)
        .await
        .unwrap();
    let c = coord.clone();
    let handle = tokio::spawn(async move { c.approve_pending_batch("batch_toctou").await });
    tokio::time::sleep(Duration::from_millis(60)).await;

    // Edit task's strm_output_dir while approval is waiting on strm_dir_locks.
    task.strm_output_dir = strm_dir_b.to_string_lossy().to_string();
    db.upsert_task(&task).await.unwrap();
    drop(fs_guard);

    let res = tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("approval should finish promptly after lock release")
        .unwrap();
    assert!(
        res.is_err(),
        "approval must fail closed when task STRM roots change while waiting on lock"
    );
    assert!(
        target.exists(),
        "target file must not be deleted on TOCTOU mismatch"
    );
    assert!(db
        .get_pending_approval("batch_toctou")
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_blocks_strm_root_alias_folder_delete_and_obstructed_meta() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("approve_root_alias.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("Show");
    let safe_strm = strm_dir.join("Safe.strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(&safe_strm, "/mnt/Safe.mkv").unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_root_alias".into();
    task.name = "RootAliasTask".into();
    task.direct_folder_delete_fastpath = true;
    db.upsert_task(&task).await.unwrap();

    let root_alias = show_dir.join("..");
    let batch_alias = PendingApprovalBatch {
        id: "batch_root_alias".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "root alias guard test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![root_alias.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_alias).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch_alias.id).await.unwrap();
    assert_eq!(stats.folders_fast_deleted, 0);
    assert!(
        strm_dir.exists() && safe_strm.exists(),
        "non-canonical alias of strm_root must never delete strm_root or its contents"
    );

    // Obstructed metadata delete (directory at a confined .nfo path) must fail and retain row.
    let obstructed_meta = strm_dir.join("Blocked.nfo");
    std::fs::create_dir_all(&obstructed_meta).unwrap();
    let batch_obstructed = PendingApprovalBatch {
        id: "batch_obstructed_meta".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "obstructed meta test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![obstructed_meta.to_string_lossy().to_string()],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch_obstructed).await.unwrap();
    assert!(
        coord
            .approve_pending_batch(&batch_obstructed.id)
            .await
            .is_err(),
        "obstructed metadata delete must return Err"
    );
    assert!(db
        .get_pending_approval(&batch_obstructed.id)
        .await
        .unwrap()
        .is_some());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reject_pending_batch_preserves_batch_when_ignored_meta_write_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db_path = tmp.path().join("reject_fail.db");
    let db = Database::open(&db_path).unwrap();
    let mut task = make_test_meta_task("drv_reject_fail", &strm_dir, &mount_dir);
    task.id = "task_reject_fail".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_reject_fail".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.mka".into(),
            drive_id: task.drive_id.clone(),
            file_id: "f1".into(),
            rel_path: "big.mka".into(),
            full_cloud_path: "/big.mka".into(),
            dst_path: strm_dir.join("big.mka").to_string_lossy().to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 200 * 1024 * 1024,
            limit_mb: 100,
        }],
    };
    db.save_pending_approval(&batch).await.unwrap();

    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute_batch("DROP TABLE ignored_oversized_meta;")
            .unwrap();
    }

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let err = coord
        .reject_pending_batch(&batch.id, true)
        .await
        .expect_err("reject_pending_batch must fail when ignored_oversized_meta write fails");
    assert!(!err.to_string().is_empty());
    assert!(
        db.get_pending_approval(&batch.id).await.unwrap().is_some(),
        "pending batch must remain intact when record_ignored_oversized_meta fails"
    );
    assert!(
        db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled,
        "task reminder setting must remain enabled when ignored meta write fails"
    );
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_oversized_meta_empty_selected_keys_rejected_and_partial_failure_pruned() {
    let tmp = tempfile::tempdir().unwrap();
    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(mount_dir.join("ok.mka"), b"ok-payload").unwrap();
    std::fs::write(mount_dir.join("ignored.mka"), b"ignored-payload").unwrap();

    let db = Database::open(&tmp.path().join("partial_approve.db")).unwrap();
    let mut task = make_test_meta_task("drv_partial_meta", &strm_dir, &mount_dir);
    task.id = "task_partial_meta".into();
    task.meta_download_source = MetaDownloadSource::LocalMount;
    db.upsert_task(&task).await.unwrap();

    let make_item = |name: &str, size: i64| PendingOversizedMetaItem {
        item_key: name.into(),
        drive_id: task.drive_id.clone(),
        file_id: String::new(),
        rel_path: name.into(),
        full_cloud_path: name.into(),
        dst_path: strm_dir.join(name).to_string_lossy().to_string(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        use_local_mount: true,
        file_size: size,
        limit_mb: 100,
    };

    let batch = PendingApprovalBatch {
        id: "batch_partial_meta".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_item("ok.mka", 150 * 1024 * 1024),
            make_item("missing.mka", 180 * 1024 * 1024),
            make_item("ignored.mka", 220 * 1024 * 1024),
        ],
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    assert!(coord
        .approve_pending_batch_with_selection(&batch.id, Some(vec![]))
        .await
        .is_err());
    assert!(coord
        .spawn_approve_pending_batch_with_selection(&batch.id, Some(vec![]))
        .await
        .is_err());
    assert!(!strm_dir.join("ok.mka").exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_some());

    let stats = coord
        .approve_pending_batch_with_selection(
            &batch.id,
            Some(vec!["ok.mka".into(), "missing.mka".into()]),
        )
        .await
        .unwrap();
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(!stats.errors.is_empty());
    assert_eq!(stats.sample_actions, vec!["[放行超大元数据] ok.mka"]);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("ok.mka")).unwrap(),
        "ok-payload"
    );
    assert!(!strm_dir.join("ignored.mka").exists());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("ignored.mka"),
        Some(&(220 * 1024 * 1024))
    );

    let remaining = db
        .get_pending_approval(&batch.id)
        .await
        .unwrap()
        .expect("failed item must remain in pending batch");
    assert_eq!(remaining.oversized_meta_items.len(), 1);
    assert_eq!(remaining.oversized_meta_items[0].item_key, "missing.mka");

    std::fs::write(mount_dir.join("missing.mka"), b"recovered-payload").unwrap();
    let retry_stats = coord
        .approve_pending_batch_with_selection(&batch.id, None)
        .await
        .unwrap();
    assert_eq!(retry_stats.meta_downloaded, 1);
    assert!(retry_stats.errors.is_empty());
    assert_eq!(
        retry_stats.sample_actions,
        vec!["[放行超大元数据] missing.mka"]
    );
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_refreshes_expected_sets_on_token_drift_during_meta_transfer() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct DownloadBarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_drift", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_dl_nfo",
            get(|State(st): State<DownloadBarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<downloaded_nfo/>"
            }),
        )
        .with_state(DownloadBarrierState {
            dl_entered_tx,
            dl_release_rx,
        });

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

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("token_drift.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_drift");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed genuine orphans to confirm orphan cleanup still removes truly stale files.
    let stale_strm = strm_dir.join("Stale.strm");
    let stale_nfo = strm_dir.join("Stale.nfo");
    std::fs::write(&stale_strm, "/mnt/Stale.mkv").unwrap();
    std::fs::write(&stale_nfo, "<stale/>").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_drift", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_drift".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DriftDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_drift".into(),
                parent_id: "drv_drift".into(),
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
                id: "vid_keep".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "Keep.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_dl_nfo".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "MovieA.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 17,
                md5_checksum: "md5_dl_a".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_drift", &strm_dir, &mount_dir);
    task.id = "task_drift".into();
    task.cloud_monitor_path = "/DriftDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.circuit_breaker_enabled = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_drift", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach deferred metadata download barrier")
        .unwrap();

    // Simulate a concurrent incremental sync committing new nodes, advancing start_page_token,
    // and writing the corresponding STRM and metadata files during the transfer lock gap.
    let new_strm = strm_dir.join("NewEp.strm");
    let new_nfo = strm_dir.join("NewEp.nfo");
    {
        let _inc_fs_guard = coord
            .lock_for_strm_dir_cancellable(&strm_dir, None)
            .await
            .expect("strm_dir_locks must be free during deferred metadata transfer");
        let drive_lock = coord.lock_for_drive("drv_drift");
        let _inc_drive_guard = drive_lock.lock().await;

        db.upsert_nodes_batch(&[
            CloudNode {
                id: "vid_inc_new".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "NewEp.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2 * 1024 * 1024,
                md5_checksum: "md5_inc_vid".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "meta_inc_new".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "NewEp.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_inc_nfo".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ])
        .await
        .unwrap();

        let mut drifted_drive = db.get_drive("drv_drift").await.unwrap().unwrap();
        drifted_drive.start_page_token = "tok_2".into();
        drifted_drive.total_nodes = 5;
        db.upsert_drive(&drifted_drive).await.unwrap();

        std::fs::write(&new_strm, "/mnt/NewEp.mkv").unwrap();
        std::fs::write(&new_nfo, "<inc_new_nfo/>").unwrap();
    }

    let _ = dl_release_tx.send(true);
    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must finish after download barrier release")
        .unwrap()
        .unwrap();

    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.strm_deleted, 1);
    assert_eq!(stats.meta_deleted_or_gc, 1);
    assert!(
        new_strm.exists(),
        "concurrent incremental STRM must be preserved after token-drift refresh"
    );
    assert!(
        new_nfo.exists(),
        "concurrent incremental metadata must be preserved after token-drift refresh"
    );
    assert!(strm_dir.join("Keep.strm").exists());
    assert!(strm_dir.join("MovieA.nfo").exists());
    assert!(!stale_strm.exists(), "genuine stale STRM must be deleted");
    assert!(
        !stale_nfo.exists(),
        "genuine local-only metadata must be deleted"
    );
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_retains_strm_dir_lock_when_no_deferred_meta_transfers() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("lock_retain.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_retain");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let keep_strm = strm_dir.join("Keep.strm");
    let stale_strm = strm_dir.join("Stale.strm");
    std::fs::write(&stale_strm, "/mnt/Stale.mkv").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_retain", "proj_retain", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_retain".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RetainDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_retain_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_retain".into(),
                parent_id: "drv_retain".into(),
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
                id: "vid_keep".into(),
                drive_id: "drv_retain".into(),
                parent_id: "dir_movies".into(),
                name: "Keep.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_retain", &strm_dir, &mount_dir);
    task.id = "task_retain".into();
    task.cloud_monitor_path = "/RetainDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = false;
    task.local_only_policy = MetaLocalOnlyPolicy::KeepLocal;
    task.circuit_breaker_enabled = false;
    db.upsert_task(&task).await.unwrap();

    // Hold drive_locks so full sync acquires strm_dir_locks first and parks at snapshot load.
    let cfg = db.load_config().unwrap();
    let drive_lock = coord.lock_for_drive("drv_retain");
    let drive_guard = drive_lock.lock_owned().await;

    let coord_sync = coord.clone();
    let task_sync = task.clone();
    let sync_handle = tokio::spawn(async move {
        coord_sync
            .run_task_full_sync_body_inner(
                task_sync,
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
    });

    tokio::time::timeout(Duration::from_secs(2), async {
        while coord.try_lock_strm_dir(&strm_dir).is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("full sync must acquire strm_dir_locks before waiting on drive_locks");

    // Park a competing strm_dir_locks waiter before releasing drive_locks. If full sync dropped
    // strm_dir_locks before orphan cleanup, this waiter could observe the intermediate state.
    let coord_waiter = coord.clone();
    let strm_dir_waiter = strm_dir.clone();
    let keep_strm_waiter = keep_strm.clone();
    let stale_strm_waiter = stale_strm.clone();
    let waiter_handle = tokio::spawn(async move {
        let _guard = coord_waiter
            .lock_for_strm_dir_cancellable(&strm_dir_waiter, None)
            .await
            .unwrap();
        (keep_strm_waiter.exists(), stale_strm_waiter.exists())
    });

    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(drive_guard);

    let (keep_exists_on_acquire, stale_exists_on_acquire) =
        tokio::time::timeout(Duration::from_secs(5), waiter_handle)
            .await
            .expect("competing strm_dir_locks waiter must acquire lock after orphan cleanup")
            .unwrap();
    let (stats, _) = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("full sync must complete")
        .unwrap()
        .unwrap();

    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.strm_deleted, 1);
    assert!(
        keep_exists_on_acquire,
        "new STRM must already exist when competing waiter acquires strm_dir_locks"
    );
    assert!(
        !stale_exists_on_acquire,
        "stale STRM must already be deleted before strm_dir_locks is released"
    );
    coord.shutdown_log_writer().await;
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

#[tokio::test]
async fn test_approve_oversized_meta_cloud_drive_api_and_token_exchange() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::{HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };

    #[derive(Clone, Default)]
    struct CloudMockState {
        token_hits: Arc<AtomicUsize>,
        requested_files: Arc<Mutex<Vec<String>>>,
    }

    async fn handle_token(AxumState(st): AxumState<CloudMockState>) -> Json<serde_json::Value> {
        st.token_hits.fetch_add(1, Ordering::SeqCst);
        Json(serde_json::json!({ "access_token": "cloud-appr-tok", "expires_in": 3600 }))
    }

    async fn handle_download(
        AxumState(st): AxumState<CloudMockState>,
        AxumPath(file_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> (StatusCode, String) {
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth != "Bearer cloud-appr-tok" {
            return (StatusCode::UNAUTHORIZED, "missing token".into());
        }
        st.requested_files.lock().push(file_id.clone());
        (StatusCode::OK, format!("cloud-payload:{}", file_id))
    }

    let state = CloudMockState::default();
    let app = Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:file_id", get(handle_download))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let db = Database::open(&tmp.path().join("cloud_appr.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_cloud_appr", String::new());
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_test_drive_record("drv_cloud_appr", "CloudDrive", "1");
    drive.account_id = acc.id.clone();
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_cloud_appr".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let make_cloud_item = |key: &str, file_id: &str, size: i64| PendingOversizedMetaItem {
        item_key: key.into(),
        drive_id: drive.drive_id.clone(),
        file_id: file_id.into(),
        rel_path: key.into(),
        full_cloud_path: format!("/CloudDrive/{}", key),
        dst_path: strm_dir.join(key).to_string_lossy().to_string(),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size: size,
        limit_mb: 100,
    };
    let batch = PendingApprovalBatch {
        id: "batch_cloud_ok".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cloud oversized meta".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_cloud_item("selected.mka", "f_cloud_sel", 180 * 1024 * 1024),
            make_cloud_item("unselected.mka", "f_cloud_ign", 240 * 1024 * 1024),
        ],
    };
    db.save_pending_approval(&batch).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let stats = coord
        .approve_pending_batch_with_selection(&batch.id, Some(vec!["selected.mka".into()]))
        .await
        .expect("cloud DriveApi oversized approval should succeed");
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        *state.requested_files.lock(),
        vec!["f_cloud_sel".to_string()]
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("selected.mka")).unwrap(),
        "cloud-payload:f_cloud_sel"
    );
    assert!(!strm_dir.join("unselected.mka").exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("unselected.mka"),
        Some(&(240 * 1024 * 1024))
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_oversized_meta_confinement_rejection_and_partial_failure_retention() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    #[derive(Clone, Default)]
    struct PartialCloudState {
        requested_files: Arc<Mutex<Vec<String>>>,
    }

    async fn handle_token() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "access_token": "cloud-partial-tok", "expires_in": 3600 }))
    }

    async fn handle_download(
        AxumState(st): AxumState<PartialCloudState>,
        AxumPath(file_id): AxumPath<String>,
    ) -> (StatusCode, String) {
        st.requested_files.lock().push(file_id.clone());
        if file_id == "f_cloud_fail" {
            // HTTP 400 fails deterministically without poisoning the account pool.
            return (StatusCode::BAD_REQUEST, "bad cloud file".into());
        }
        (StatusCode::OK, format!("ok-bytes:{}", file_id))
    }

    let state = PartialCloudState::default();
    let app = Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:file_id", get(handle_download))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("strm");
    let outside_dir = tmp.path().join("outside");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let db = Database::open(&tmp.path().join("cloud_partial_confine.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_cloud_part", String::new());
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_test_drive_record("drv_cloud_part", "CloudDrive", "1");
    drive.account_id = acc.id.clone();
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_cloud_part".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let outside_dst = outside_dir.join("escape.mka");
    let make_item = |key: &str, file_id: &str, dst: PathBuf, size: i64| PendingOversizedMetaItem {
        item_key: key.into(),
        drive_id: drive.drive_id.clone(),
        file_id: file_id.into(),
        rel_path: key.into(),
        full_cloud_path: format!("/CloudDrive/{}", key),
        dst_path: dst.to_string_lossy().to_string(),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size: size,
        limit_mb: 100,
    };
    let batch = PendingApprovalBatch {
        id: "batch_cloud_partial".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "cloud partial batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![
            make_item(
                "good.mka",
                "f_cloud_good",
                strm_dir.join("good.mka"),
                150 * 1024 * 1024,
            ),
            make_item(
                "escape.mka",
                "f_cloud_escape",
                outside_dst.clone(),
                170 * 1024 * 1024,
            ),
            make_item(
                "fail.mka",
                "f_cloud_fail",
                strm_dir.join("fail.mka"),
                190 * 1024 * 1024,
            ),
            make_item(
                "muted.mka",
                "f_cloud_muted",
                strm_dir.join("muted.mka"),
                210 * 1024 * 1024,
            ),
        ],
    };
    db.save_pending_approval(&batch).await.unwrap();

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let stats = coord
        .approve_pending_batch_with_selection(
            &batch.id,
            Some(vec![
                "good.mka".into(),
                "escape.mka".into(),
                "fail.mka".into(),
            ]),
        )
        .await
        .unwrap();

    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.meta_oversize_skipped, 1);
    assert!(
        stats
            .errors
            .iter()
            .any(|e| e.contains("escape.mka") && e.contains("超出任务输出目录")),
        "out-of-root dst_path must record confinement rejection error: {:?}",
        stats.errors
    );
    assert!(
        stats.errors.len() >= 2,
        "both confinement rejection and HTTP 400 failure must appear in stats.errors: {:?}",
        stats.errors
    );
    assert!(
        !outside_dst.exists(),
        "out-of-root file must never be written"
    );
    let requested = state.requested_files.lock().clone();
    assert!(
        !requested.iter().any(|id| id == "f_cloud_escape"),
        "out-of-root item must skip DriveApi download entirely"
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("good.mka")).unwrap(),
        "ok-bytes:f_cloud_good"
    );
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("muted.mka"),
        Some(&(210 * 1024 * 1024))
    );

    let retained = db
        .get_pending_approval(&batch.id)
        .await
        .unwrap()
        .expect("partial failure must retain failed items in pending_approvals");
    let retained_keys: Vec<&str> = retained
        .oversized_meta_items
        .iter()
        .map(|i| i.item_key.as_str())
        .collect();
    assert_eq!(retained_keys, vec!["escape.mka", "fail.mka"]);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_unblocks_overlapping_approve_pending_batch_during_http_transfer() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct BarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let state = BarrierState {
        dl_entered_tx,
        dl_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_approve_unblock.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_overlap");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let stale_strm = strm_dir.join("StaleApproved.strm");
    std::fs::write(&stale_strm, "/mount/StaleApproved.mkv").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_unblock", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_unblock_nfo",
            get(|State(st): State<BarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<unblocked_nfo/>"
            }),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_unblock", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_unblock".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UnblockDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_unblock".into(),
                parent_id: "drv_unblock".into(),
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
                id: "file_unblock_nfo".into(),
                drive_id: "drv_unblock".into(),
                parent_id: "dir_movies".into(),
                name: "MovieA.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_unblock".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_unblock", &strm_dir, &mount_dir);
    task.id = "task_unblock".into();
    task.cloud_monitor_path = "/UnblockDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_overlap_unblock".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "overlapping approval during full sync".into(),
        breaker_meta: None,
        delete_strm_paths: vec![stale_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_unblock", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach mock HTTP metadata download")
        .unwrap();

    // Overlapping approval must finish while the mock HTTP download remains blocked.
    let approval_stats = tokio::time::timeout(
        Duration::from_secs(2),
        coord.approve_pending_batch("batch_overlap_unblock"),
    )
    .await
    .expect("approve_pending_batch must not block on full sync HTTP metadata download")
    .unwrap();
    assert_eq!(approval_stats.strm_deleted, 1);
    assert!(
        !stale_strm.exists(),
        "approved stale STRM must be deleted while full sync HTTP transfer is paused"
    );

    // Holding strm_dir_locks must block staged commit until released.
    let commit_blocker = coord
        .lock_for_strm_dir_cancellable(&strm_dir, None)
        .await
        .unwrap();
    let _ = dl_release_tx.send(true);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !strm_dir.join("MovieA.nfo").exists(),
        "staged metadata commit must wait for strm_dir_locks before writing target file"
    );
    drop(commit_blocker);

    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must finish after releasing commit lock")
        .unwrap()
        .unwrap();
    assert_eq!(stats.meta_downloaded, 1);
    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("MovieA.nfo")).unwrap(),
        "<unblocked_nfo/>"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_concurrent_folder_delete_during_download_does_not_recreate_folder() {
    use axum::{
        body::Bytes,
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct ConcurrentDeleteState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
        uploaded_payload: Arc<Mutex<Vec<u8>>>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let uploaded_payload = Arc::new(Mutex::new(Vec::new()));
    let state = ConcurrentDeleteState {
        dl_entered_tx,
        dl_release_rx,
        uploaded_payload: Arc::clone(&uploaded_payload),
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_concurrent_del.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_del_safe");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Local metadata file newer than cloud triggers an overwrite upload snapshotted under fs_guard.
    let keep_nfo = strm_dir.join("Keep.nfo");
    std::fs::write(&keep_nfo, "<snapshot_v1/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_delsafe", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_show_nfo",
            get(|State(st): State<ConcurrentDeleteState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<orphan_if_recreated/>"
            }),
        )
        .route(
            "/upload/drive/v3/files/file_keep_nfo",
            patch(
                |State(st): State<ConcurrentDeleteState>, body: Bytes| async move {
                    *st.uploaded_payload.lock() = body.to_vec();
                    Json(json!({
                        "id": "file_keep_nfo",
                        "name": "Keep.nfo",
                        "parents": ["dir_movies"],
                        "mimeType": "text/xml",
                        "size": "14",
                        "md5Checksum": "md5_keep_uploaded",
                        "modifiedTime": "2026-01-03T00:00:00Z"
                    }))
                },
            ),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_delsafe", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_delsafe".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DelSafeDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 5,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "drv_delsafe".into(),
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
                id: "dir_show_a".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_movies".into(),
                name: "ShowA".into(),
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
                id: "file_show_mkv".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_show_a".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_mkv".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_show_nfo".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_show_a".into(),
                name: "Ep01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 22,
                md5_checksum: "md5_show_nfo".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_keep_nfo".into(),
                drive_id: "drv_delsafe".into(),
                parent_id: "dir_movies".into(),
                name: "Keep.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 10,
                md5_checksum: "old_cloud_md5".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_delsafe", &strm_dir, &mount_dir);
    task.id = "task_delsafe".into();
    task.cloud_monitor_path = "/DelSafeDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.num_threads = 1;
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_delsafe", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach unlocked metadata download")
        .unwrap();

    let show_dir = strm_dir.join("ShowA");
    assert!(
        show_dir.is_dir(),
        "initial reconciliation must have created ShowA before releasing strm_dir_locks"
    );
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be free during metadata HTTP download"
    );

    // Simulate a concurrent job deleting ShowA and mutating Keep.nfo while unlocked.
    std::fs::remove_dir_all(&show_dir).unwrap();
    std::fs::write(&keep_nfo, "<mutated_after_snapshot/>").unwrap();

    let _ = dl_release_tx.send(true);
    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must complete after download barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(stats.meta_downloaded, 0);
    assert_eq!(stats.meta_uploaded, 1);
    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert!(
        !show_dir.exists(),
        "deleted target folder must not be recreated by staged metadata commit"
    );
    assert!(
        !show_dir.join("Ep01.nfo").exists(),
        "orphan metadata file must not be written into deleted folder"
    );
    let uploaded_text = String::from_utf8_lossy(&uploaded_payload.lock()).to_string();
    assert!(
        uploaded_text.contains("<snapshot_v1/>"),
        "metadata upload must use bytes snapshotted while strm_dir_locks was held, got: {}",
        uploaded_text
    );
    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(super::super::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up when staged files are skipped"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
