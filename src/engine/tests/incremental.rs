use super::*;
use crate::db::Database;
use crate::engine::full_sync::PendingMetaDl;
use crate::engine::incremental::PendingTaskDownstream;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::pool::ResolvedReadPool;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::{IntegrationDispatcher, RcloneRefreshHint};
use crate::metadata::*;
use crate::models::*;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test]
async fn test_apply_changes_to_task_lazy_delete_guard_skips_walk_when_zero_deletes() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    // Seed an existing STRM file
    std::fs::write(
        strm_dir.join("ShowA/Existing.strm"),
        b"/mnt/ShowA/Existing.mkv",
    )
    .unwrap();

    let db = Database::open(&tmp_dir.join("lazy.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = GoogleAccount {
        id: "acc_lazy".into(),
        name: "Acc".into(),
        email: "lazy@example.com".into(),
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
        drive_id: "drv_lazy".into(),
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
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let mut task = SyncTask {
        id: "task_lazy".into(),
        name: "LazyTask".into(),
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
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    // 1) Addition-only batch (planned_strm_deletes == 0) must NOT call count_surviving_main_strms
    test_reset_count_surviving_calls_for_dir(&strm_dir);
    let add_change = ResolvedCloudChange {
        file_id: "f_new".into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: "f_new".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "NewEp.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "abc".into(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };
    let (stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &[add_change],
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(stats.strm_created, 1);
    assert!(strm_dir.join("ShowA/NewEp.strm").exists());
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // 2) Delete in dry_run mode must also skip count_surviving_main_strms
    let del_change = ResolvedCloudChange {
        file_id: "f_exist".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/Existing.mkv".into()),
        new_path: None,
        old_name: "Existing.mkv".into(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let _ = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            std::slice::from_ref(&del_change),
            &overlay,
            &cfg,
            "inc",
            true,
        )
        .await
        .unwrap();
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // Single-file delete under default-like limits cannot trigger circuit breaker and skips disk scan.
    let (del_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            std::slice::from_ref(&del_change),
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(del_stats.strm_deleted, 1);
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // Real delete with circuit_breaker_enabled=false also skips count_surviving_main_strms.
    task.circuit_breaker_enabled = false;
    test_reset_count_surviving_calls_for_dir(&strm_dir);
    let del_new = ResolvedCloudChange {
        file_id: "f_new".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
        new_path: None,
        old_name: "NewEp.mkv".into(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let (del_stats2, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &[del_new],
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(del_stats2.strm_deleted, 1);
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);
}

#[tokio::test]
async fn test_apply_changes_to_task_bounded_delete_guard_scans_when_threshold_reachable() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let show_a_root = strm_dir.join("ShowA");
    let show_b_root = strm_dir.join("ShowB");
    std::fs::create_dir_all(&show_a_root).unwrap();
    std::fs::create_dir_all(&show_b_root).unwrap();

    // Seed 30 files in ShowA (more than the 21-file wipeout bound for 20 deletes)
    // and 5 files in ShowB so bounded multi-root scanning stops on ShowA.
    for i in 1..=30 {
        std::fs::write(
            show_a_root.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }
    for i in 1..=5 {
        std::fs::write(
            show_b_root.join(format!("Extra{:02}.strm", i)),
            format!("/mnt/ShowB/Extra{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.join("bounded.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = GoogleAccount {
        id: "acc_bounded".into(),
        name: "Acc".into(),
        email: "bounded@example.com".into(),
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
        drive_id: "drv_bounded".into(),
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
        total_nodes: 35,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let task = SyncTask {
        id: "task_bounded".into(),
        name: "BoundedTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![
            TaskFolderMapping {
                cloud_path: "/MediaDrive/ShowA".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "ShowA".into(),
                local_mount_path: "/mnt/ShowA".into(),
            },
            TaskFolderMapping {
                cloud_path: "/MediaDrive/ShowB".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "ShowB".into(),
                local_mount_path: "/mnt/ShowB".into(),
            },
        ],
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
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    test_reset_count_surviving_calls_for_dir(&show_a_root);
    test_reset_count_surviving_calls_for_dir(&show_b_root);

    // 20 net deletes under default limits requires Bounded(21). RootA has 30 files, so
    // the scan stops on RootA at 21 and never visits RootB; circuit breaker does not trip.
    let del_changes: Vec<ResolvedCloudChange> = (1..=20)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_ep_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();

    let (stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &del_changes,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(!stats.circuit_breaker_triggered);
    assert!(stats.pending_approval_id.is_none());
    assert_eq!(stats.strm_deleted, 20);
    assert_eq!(test_count_surviving_calls_for_dir(&show_a_root), 1);
    assert_eq!(test_count_surviving_calls_for_dir(&show_b_root), 0);
}

#[tokio::test]
async fn test_apply_changes_to_task_concurrent_meta_downloads_o1_pool_and_ordering() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::{HeaderMap, StatusCode},
        routing::get,
        Router,
    };

    #[derive(Clone)]
    struct MockDriveState {
        in_flight: Arc<AtomicUsize>,
        max_in_flight: Arc<AtomicUsize>,
        tokens_seen: Arc<Mutex<HashSet<String>>>,
        delay_ms: u64,
    }

    async fn handle_download(
        AxumState(st): AxumState<MockDriveState>,
        AxumPath(file_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> (StatusCode, String) {
        let cur = st.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        st.max_in_flight.fetch_max(cur, Ordering::AcqRel);
        if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
            st.tokens_seen.lock().insert(auth.to_string());
        }
        tokio::time::sleep(Duration::from_millis(st.delay_ms)).await;
        st.in_flight.fetch_sub(1, Ordering::AcqRel);
        (StatusCode::OK, format!("<nfo>{}</nfo>", file_id))
    }

    let mock_state = MockDriveState {
        in_flight: Arc::new(AtomicUsize::new(0)),
        max_in_flight: Arc::new(AtomicUsize::new(0)),
        tokens_seen: Arc::new(Mutex::new(HashSet::new())),
        delay_ms: 60,
    };
    let app = Router::new()
        .route("/files/:file_id", get(handle_download))
        .with_state(mock_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let strm_dir_2 = tmp_dir.join("strm2");
    let mount_dir = tmp_dir.join("mnt");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&strm_dir_2).unwrap();

    let db = Database::open(&tmp_dir.join("inc_meta.db")).unwrap();
    let hub = GoogleDriveHub::new("", 1000.0).unwrap();
    hub.set_test_drive_api_base(format!("http://{}", addr));

    let mut pool_account_ids = Vec::new();
    for i in 0..4 {
        let acc = make_test_sa_account(&format!("sa_dl_{}", i), &format!("proj_{}", i), true);
        hub.seed_test_access_token(&acc.id, &format!("tok_{}", acc.id));
        db.upsert_account(&acc).await.unwrap();
        pool_account_ids.push(acc.id);
    }
    let primary_acc = db.get_account("sa_dl_0").await.unwrap().unwrap();
    let pool = AccountPool {
        id: "pool_dl_4".into(),
        name: "Download Pool 4".into(),
        description: String::new(),
        account_ids: pool_account_ids,
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 8,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_meta".into(),
        account_id: primary_acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "10".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 20,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());
    let task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    // Build M = 12 metadata files interleaved with 2 STRM videos + 1 new folder.
    let mut changes: Vec<ResolvedCloudChange> = Vec::new();
    changes.push(ResolvedCloudChange {
        file_id: "dir_show".into(),
        is_dir: true,
        old_path: None,
        new_path: Some("/MediaDrive/ShowA".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: None,
        deleted_subtree_files: 0,
    });
    let mut expected_event_order: Vec<(&str, String)> = Vec::new();
    for i in 0..12 {
        if i == 0 || i == 6 {
            let ep_name = format!("Ep{:02}.mkv", i);
            let cp = format!("/MediaDrive/ShowA/{}", ep_name);
            expected_event_order.push(("strm", cp.clone()));
            changes.push(ResolvedCloudChange {
                file_id: format!("vid_{:02}", i),
                is_dir: false,
                old_path: None,
                new_path: Some(cp),
                old_name: String::new(),
                old_parent_id: String::new(),
                old_md5: String::new(),
                old_size: 0,
                new_node: Some(CloudNode {
                    id: format!("vid_{:02}", i),
                    drive_id: drive.drive_id.clone(),
                    parent_id: "dir_show".into(),
                    name: ep_name,
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 1024 * 1024 * 50,
                    md5_checksum: format!("md5_v_{}", i),
                    modified_time: 100,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                }),
                deleted_subtree_files: 0,
            });
        }
        let nfo_name = format!("Ep{:02}.nfo", i);
        let cp = format!("/MediaDrive/ShowA/{}", nfo_name);
        let fid = format!("meta_{:02}", i);
        expected_event_order.push(("metadata", cp.clone()));
        changes.push(ResolvedCloudChange {
            file_id: fid.clone(),
            is_dir: false,
            old_path: None,
            new_path: Some(cp),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: fid,
                drive_id: drive.drive_id.clone(),
                parent_id: "dir_show".into(),
                name: nfo_name,
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 64,
                md5_checksum: format!("md5_m_{}", i),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        });
    }
    expected_event_order.push(("folder", "/MediaDrive/ShowA".to_string()));

    db.reset_query_stats();
    let t0 = Instant::now();
    let (stats, pd) = coord
        .apply_changes_to_task(
            &task,
            &primary_acc,
            &drive,
            &changes,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    let elapsed_ms = t0.elapsed().as_millis();

    assert_eq!(stats.strm_created, 2);
    assert_eq!(stats.meta_downloaded, 12);
    assert!(
        stats.errors.is_empty(),
        "Unexpected errors: {:?}",
        stats.errors
    );

    for i in 0..12 {
        let p = strm_dir.join(format!("ShowA/Ep{:02}.nfo", i));
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            format!("<nfo>meta_{:02}</nfo>", i)
        );
    }

    // Verify O(1) SQLite queries (zero per-file get_drive or get_account loops).
    let qstats = db.query_stats();
    assert_eq!(
        qstats.get_drive_calls, 0,
        "Incremental metadata downloads must reuse already-loaded DriveRecord"
    );
    assert_eq!(qstats.list_drives_calls, 0);
    assert_eq!(
        qstats.get_pool_calls, 1,
        "Read pool must be resolved at most once per sync batch"
    );
    assert_eq!(qstats.get_accounts_by_ids_calls, 1);
    assert_eq!(qstats.get_account_calls, 0);

    // Regression guard: must execute concurrently across multiple pool accounts and beat serial baseline.
    let peak = mock_state.max_in_flight.load(Ordering::Acquire);
    assert!(
        peak >= 4,
        "Expected concurrent metadata downloads (peak >= 4), observed peak_in_flight = {}",
        peak
    );
    let distinct_tokens = mock_state.tokens_seen.lock().len();
    assert!(
        distinct_tokens >= 2,
        "Expected downloads distributed across multiple pool accounts, saw {}",
        distinct_tokens
    );
    let serial_baseline_ms = 12 * mock_state.delay_ms as u128;
    assert!(
        elapsed_ms < serial_baseline_ms,
        "Concurrent download ({} ms) must be faster than serial baseline ({} ms)",
        elapsed_ms,
        serial_baseline_ms
    );

    // Verify exact DownstreamChangeEvent ordering (interleaved STRM + metadata, then folder).
    let pd = pd.expect("pending downstream must be present");
    let actual_order: Vec<(&str, String)> = pd
        .downstream_events
        .iter()
        .map(|e| (e.media_kind.as_str(), e.cloud_rel_path.clone()))
        .collect();
    assert_eq!(actual_order, expected_event_order);

    // Verify a shared cached_read_pool across multiple tasks resolves SQLite pool ONLY ONCE.
    let task2 = make_test_meta_task(&drive.drive_id, &strm_dir_2, &mount_dir);
    let mut shared_pool: Option<ResolvedReadPool> = None;
    let overlay_arc = Arc::new(overlay.clone());
    db.reset_query_stats();
    let (s1, _, _, _) = coord
        .apply_changes_to_task_with_pool(
            &task,
            &primary_acc,
            &drive,
            &changes,
            &overlay_arc,
            &cfg,
            "inc",
            false,
            &mut shared_pool,
        )
        .await
        .unwrap();
    let (s2, _, _, _) = coord
        .apply_changes_to_task_with_pool(
            &task2,
            &primary_acc,
            &drive,
            &changes,
            &overlay_arc,
            &cfg,
            "inc",
            false,
            &mut shared_pool,
        )
        .await
        .unwrap();
    assert_eq!(s1.meta_downloaded, 12);
    assert_eq!(s2.meta_downloaded, 12);
    let batch_qstats = db.query_stats();
    assert_eq!(batch_qstats.get_pool_calls, 1);
    assert_eq!(batch_qstats.get_accounts_by_ids_calls, 1);
    assert_eq!(batch_qstats.get_drive_calls, 0);
    assert_eq!(batch_qstats.get_account_calls, 0);

    server_handle.abort();
}

#[tokio::test]
async fn test_apply_changes_to_task_dry_run_and_local_mount_metadata() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mnt");
    std::fs::create_dir_all(mount_dir.join("ShowB")).unwrap();
    std::fs::write(mount_dir.join("ShowB/poster.jpg"), b"JPEGDATA").unwrap();
    std::fs::write(mount_dir.join("ShowB/movie.nfo"), b"<movie/>").unwrap();

    let db = Database::open(&tmp_dir.join("modes.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 100.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = make_test_sa_account("sa_mode", "proj_m", true);
    let drive = DriveRecord {
        drive_id: "drv_mode".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: "missing_pool".into(),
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
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let changes = vec![
        ResolvedCloudChange {
            file_id: "m1".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/MediaDrive/ShowB/poster.jpg".into()),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: "m1".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_b".into(),
                name: "poster.jpg".into(),
                mime_type: "image/jpeg".into(),
                is_dir: false,
                size: 8,
                md5_checksum: String::new(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "m2".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/MediaDrive/ShowB/movie.nfo".into()),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: "m2".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_b".into(),
                name: "movie.nfo".into(),
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 8,
                md5_checksum: String::new(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        },
    ];

    // 1. Dry-run mode increments meta_downloaded without writing to disk or querying pool.
    db.reset_query_stats();
    let (dry_stats, dry_pd) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", true)
        .await
        .unwrap();
    assert_eq!(dry_stats.meta_downloaded, 2);
    assert!(dry_pd.is_none());
    assert!(!strm_dir.join("ShowB/poster.jpg").exists());
    assert_eq!(db.query_stats().get_pool_calls, 0);

    // 2. LocalMount mode copies metadata locally through the shared concurrent runner.
    task.meta_download_source = MetaDownloadSource::LocalMount;
    let (lm_stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert_eq!(lm_stats.meta_downloaded, 2);
    assert!(lm_stats.errors.is_empty(), "{:?}", lm_stats.errors);
    assert_eq!(
        std::fs::read(strm_dir.join("ShowB/poster.jpg")).unwrap(),
        b"JPEGDATA"
    );
    assert_eq!(
        std::fs::read(strm_dir.join("ShowB/movie.nfo")).unwrap(),
        b"<movie/>"
    );
}

#[tokio::test]
async fn test_concurrent_meta_downloads_429_backoff_and_pool_rotation() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::{HeaderMap, StatusCode},
        routing::get,
        Router,
    };

    #[derive(Clone)]
    struct RateLimitState {
        fail_all_429: Arc<AtomicBool>,
    }

    async fn handle_rl(
        AxumState(st): AxumState<RateLimitState>,
        AxumPath(file_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> (StatusCode, String) {
        if st.fail_all_429.load(Ordering::Acquire) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                "429 rateLimitExceeded".to_string(),
            );
        }
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth.contains("tok_rl_0") {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                "429 userRateLimitExceeded".to_string(),
            );
        }
        (StatusCode::OK, format!("ok:{}", file_id))
    }

    let rl_state = RateLimitState {
        fail_all_429: Arc::new(AtomicBool::new(false)),
    };
    let app = Router::new()
        .route("/files/:file_id", get(handle_rl))
        .with_state(rl_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let db = Database::open(&tmp_dir.join("rl.db")).unwrap();
    let hub = GoogleDriveHub::new("", 1000.0).unwrap();
    hub.set_test_drive_api_base(format!("http://{}", addr));

    let mut accts = Vec::new();
    for i in 0..3 {
        let acc = make_test_sa_account(&format!("rl_{}", i), &format!("p_{}", i), true);
        hub.seed_test_access_token(&acc.id, &format!("tok_{}", acc.id));
        accts.push(acc);
    }
    let coord = SyncCoordinator::new(db, hub, IntegrationDispatcher::new().unwrap());
    let read_pool = ResolvedReadPool {
        accounts: Arc::new(accts),
        pool_key: "pool_rl".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let make_items = |prefix: &str, count: usize| -> Vec<PendingMetaDl> {
        (0..count)
            .map(|i| {
                let fid = format!("{}_{}", prefix, i);
                PendingMetaDl {
                    node: CloudNode {
                        id: fid.clone(),
                        drive_id: "drv_rl".into(),
                        parent_id: "p".into(),
                        name: format!("{}.nfo", fid),
                        mime_type: "application/xml".into(),
                        is_dir: false,
                        size: 16,
                        md5_checksum: String::new(),
                        modified_time: 100,
                        trashed: false,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                    },
                    full_cp: format!("/MediaDrive/{}.nfo", fid),
                    rel_path: format!("{}.nfo", fid),
                    dst: strm_dir.join(format!("{}.nfo", fid)),
                    local_mount_root: String::new(),
                    use_local_mount: false,
                    is_overwrite: false,
                    require_existing_parent: false,
                }
            })
            .collect()
    };

    // 1. Account 0 returns 429; pool rotates to healthy accounts 1 & 2 and finishes all 6 files.
    let outcome = coord
        .run_concurrent_meta_downloads(make_items("rot", 6), "drv_rl", &read_pool, 6, 0, None, None)
        .await;
    assert_eq!(outcome.downloaded, 6);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);

    // 2. All accounts return 429; consecutive 429 errors trigger dynamic concurrency halving log.
    rl_state.fail_all_429.store(true, Ordering::Release);
    let outcome_rl = coord
        .run_concurrent_meta_downloads(
            make_items("all429", 6),
            "drv_rl",
            &read_pool,
            6,
            0,
            None,
            None,
        )
        .await;
    assert_eq!(outcome_rl.downloaded, 0);
    assert_eq!(outcome_rl.errors.len(), 6);
    let logs = coord.get_buffered_logs();
    assert!(
        logs.iter()
            .any(|l| l.scope == "SyncMeta" && l.message.contains("429")),
        "Expected dynamic 429 concurrency backoff warning log, got: {:?}",
        logs.iter().map(|l| &l.message).collect::<Vec<_>>()
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_duplicate_meta_dst_deduplicates_downloads_and_writes_atomically() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::StatusCode,
        routing::get,
        Router,
    };

    #[derive(Clone)]
    struct DupMockState {
        download_calls: Arc<AtomicUsize>,
    }

    async fn handle_dup_dl(
        AxumState(st): AxumState<DupMockState>,
        AxumPath(file_id): AxumPath<String>,
    ) -> (StatusCode, String) {
        st.download_calls.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(25)).await;
        (
            StatusCode::OK,
            format!("<movie id=\"{}\">intact</movie>", file_id),
        )
    }

    let mock_state = DupMockState {
        download_calls: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/files/:file_id", get(handle_dup_dl))
        .with_state(mock_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mnt");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp_dir.join("dup.db")).unwrap();
    let hub = GoogleDriveHub::new("", 1000.0).unwrap();
    hub.set_test_drive_api_base(format!("http://{}", addr));

    let acc = make_test_sa_account("sa_dup", "proj_dup", true);
    db.upsert_account(&acc).await.unwrap();
    hub.seed_test_access_token(&acc.id, "tok_dup");

    let drive = DriveRecord {
        drive_id: "drv_dup".into(),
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
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(db, hub, IntegrationDispatcher::new().unwrap());
    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.num_threads = 4;
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    // Two distinct cloud metadata entries resolving to the exact same local dst path.
    let mk_dup_change = |fid: &str| ResolvedCloudChange {
        file_id: fid.into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/MediaDrive/ShowDup/movie.nfo".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: fid.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_dup".into(),
            name: "movie.nfo".into(),
            mime_type: "application/xml".into(),
            is_dir: false,
            size: 32,
            md5_checksum: String::new(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };
    let changes = vec![mk_dup_change("meta_dup_1"), mk_dup_change("meta_dup_2")];

    // 1. Dry-run deduplicates duplicate dst candidates too.
    let (dry_stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", true)
        .await
        .unwrap();
    assert_eq!(dry_stats.meta_downloaded, 1);
    assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 0);

    // 2. Real incremental sync downloads only once, writes atomically, and emits 1 event.
    let (stats, pd) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 1);
    assert_eq!(stats.meta_downloaded, 1);
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);

    let dst_file = strm_dir.join("ShowDup").join("movie.nfo");
    assert_eq!(
        std::fs::read_to_string(&dst_file).unwrap(),
        "<movie id=\"meta_dup_1\">intact</movie>"
    );
    // No leftover temp files in dst.parent()
    let siblings: Vec<String> = std::fs::read_dir(dst_file.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(siblings, vec!["movie.nfo".to_string()]);

    let pd = pd.expect("pending downstream must be present");
    assert_eq!(pd.downstream_events.len(), 1);
    assert_eq!(pd.downstream_events[0].media_kind, "metadata");
    assert_eq!(
        pd.downstream_events[0].local_path,
        dst_file.to_string_lossy()
    );

    // 3. Direct call to run_concurrent_meta_downloads also defensively deduplicates duplicate dsts.
    mock_state.download_calls.store(0, Ordering::SeqCst);
    let direct_dst = strm_dir.join("ShowDirect").join("poster.nfo");
    let read_pool = ResolvedReadPool {
        accounts: Arc::new(vec![acc.clone()]),
        pool_key: "pool_dup".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };
    let mk_pending = |fid: &str| PendingMetaDl {
        node: CloudNode {
            id: fid.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_dup".into(),
            name: "poster.nfo".into(),
            mime_type: "application/xml".into(),
            is_dir: false,
            size: 32,
            md5_checksum: String::new(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        full_cp: "/MediaDrive/ShowDirect/poster.nfo".into(),
        rel_path: "ShowDirect/poster.nfo".into(),
        dst: direct_dst.clone(),
        local_mount_root: String::new(),
        use_local_mount: false,
        is_overwrite: false,
        require_existing_parent: false,
    };
    let direct_outcome = coord
        .run_concurrent_meta_downloads(
            vec![mk_pending("direct_1"), mk_pending("direct_2")],
            &drive.drive_id,
            &read_pool,
            4,
            0,
            None,
            None,
        )
        .await;
    assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 1);
    assert_eq!(direct_outcome.downloaded, 1);
    assert!(
        direct_outcome.errors.is_empty(),
        "{:?}",
        direct_outcome.errors
    );
    assert_eq!(direct_outcome.events.len(), 2);
    assert!(direct_outcome.events[0].is_some());
    assert!(direct_outcome.events[1].is_none());
    assert_eq!(
        std::fs::read_to_string(&direct_dst).unwrap(),
        "<movie id=\"direct_1\">intact</movie>"
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_dispatch_pending_downstream_runs_stages_concurrently() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let emby_hits = Arc::new(AtomicUsize::new(0));
    let webhook_hits = Arc::new(AtomicUsize::new(0));
    let notify_hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    // All three downstream stages must reach the barrier simultaneously to prove concurrency.
    let concurrency_barrier = Arc::new(tokio::sync::Barrier::new(3));

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post({
                let h = emby_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/webhook",
            post({
                let h = webhook_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/notify",
            post({
                let h = notify_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "e1".into(),
        name: "EmbyMain".into(),
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "w1".into(),
        name: "HookMain".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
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
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "NotifyMain".into();
    cfg.custom_notify.url = format!("{}/notify", base_url);

    let item = PendingTaskDownstream {
        cfg,
        task_name: "TaskConcurrent".into(),
        drive_id: "drv-1".into(),
        protected_roots: vec!["/strm/Movies".into()],
        downstream_events: vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/Demo (2026)/Demo.mkv".into(),
            local_path: "/strm/Movies/Demo (2026)/Demo.strm".into(),
            file_size: 1024,
        }],
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步报告".into(),
        stats: SyncExecutionStats {
            task_id: "t1".into(),
            task_name: "TaskConcurrent".into(),
            mode: "incremental".into(),
            duration_ms: 42,
            strm_created: 1,
            ..Default::default()
        },
        extra_broadcasts: Vec::new(),
    };

    tokio::time::timeout(
        Duration::from_secs(5),
        coord.dispatch_pending_downstream(vec![item]),
    )
    .await
    .expect("post-sync Emby, webhook, and notification stages must run concurrently");

    server_handle.abort();

    assert_eq!(
        max_in_flight.load(Ordering::SeqCst),
        3,
        "Emby, webhook, and notification stages must all overlap in flight"
    );
    assert_eq!(emby_hits.load(Ordering::SeqCst), 1);
    assert_eq!(webhook_hits.load(Ordering::SeqCst), 1);
    assert_eq!(notify_hits.load(Ordering::SeqCst), 1);

    let logs: Vec<_> = coord.log_ring.lock().iter().cloned().collect();
    let emby_pos = logs
        .iter()
        .position(|l| l.scope == "Emby")
        .expect("Emby log emitted");
    let webhook_pos = logs
        .iter()
        .position(|l| l.scope == "Webhook")
        .expect("Webhook log emitted");
    assert!(
        emby_pos < webhook_pos,
        "Emby logs must be emitted before Webhook logs"
    );
}

#[tokio::test]
async fn test_dispatch_pending_downstream_preserves_emby_raw_count_and_webhook_payloads() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let emby_payloads: Arc<parking_lot::Mutex<Vec<serde_json::Value>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));
    let webhook_payloads: Arc<parking_lot::Mutex<Vec<serde_json::Value>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post({
                let store = emby_payloads.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    store.lock().push(body);
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/webhook",
            post({
                let store = webhook_payloads.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    store.lock().push(body);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "e1".into(),
        name: "EmbyMain".into(),
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "w1".into(),
        name: "HookMain".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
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

    // 6 raw events collapse to 2 optimized events (1 folder create + 1 standalone delete).
    let raw_events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: "/Drive/Anime/Show".into(),
            local_path: "/strm/Anime/Show".into(),
            file_size: 0,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E01.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E01.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E02.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E02.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/poster.jpg".into(),
            local_path: "/strm/Anime/Show/poster.jpg".into(),
            file_size: 200,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E03.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E03.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/Old.mkv".into(),
            local_path: "/strm/Movies/Old.strm".into(),
            file_size: 0,
        },
    ];

    let item = PendingTaskDownstream {
        cfg,
        task_name: "TaskParity".into(),
        drive_id: "drv-1".into(),
        protected_roots: vec!["/strm/Anime".into(), "/strm/Movies".into()],
        downstream_events: raw_events,
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步报告".into(),
        stats: SyncExecutionStats::default(),
        extra_broadcasts: Vec::new(),
    };

    coord.dispatch_pending_downstream(vec![item]).await;
    server_handle.abort();

    let emby_bodies = emby_payloads.lock().clone();
    assert_eq!(emby_bodies.len(), 1);
    let updates = emby_bodies[0]["Updates"].as_array().unwrap();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["Path"], "/strm/Movies/Old.strm");
    assert_eq!(updates[0]["UpdateType"], "Deleted");
    assert_eq!(updates[1]["Path"], "/strm/Anime/Show");
    assert_eq!(updates[1]["UpdateType"], "Created");

    let webhook_bodies = webhook_payloads.lock().clone();
    assert_eq!(webhook_bodies.len(), 1);
    let changes = webhook_bodies[0]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["local_path"], "/strm/Movies/Old.strm");
    assert_eq!(changes[1]["local_path"], "/strm/Anime/Show");

    let logs: Vec<_> = coord.log_ring.lock().iter().cloned().collect();
    let emby_log = logs
        .iter()
        .find(|l| l.scope == "Emby")
        .expect("Emby summary log emitted");
    assert!(
        emby_log.message.contains("2 条变更 / 原始 6 条"),
        "expected raw_event_count=6 in Emby log, got: {}",
        emby_log.message
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_sync_releases_drive_lock_during_fetch_while_holding_inc_lock() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let (base_url, entered, release) = spawn_barrier_http_server().await;
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_inc_narrow", String::new());
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_inc_narrow".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "IncNarrowDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let entered_wait = entered.notified();
    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync_with_job(
                "drv_inc_narrow",
                "RealtimeWebhook",
                false,
                None,
                None,
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_wait)
        .await
        .expect("incremental sync must reach cloud fetch network call");

    assert!(
        coord.lock_for_drive("drv_inc_narrow").try_lock().is_ok(),
        "drive_locks must NOT be held during fetch_incremental_changes_with_progress"
    );
    assert!(
        coord
            .incremental_lock_for_drive("drv_inc_narrow")
            .try_lock()
            .is_err(),
        "drive_incremental_locks must be held to serialize overlapping incremental syncs"
    );

    release.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(45), inc_handle)
        .await
        .expect("incremental sync must exit after barrier release")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_apply_changes_to_task_with_pool_defers_pending_approval_until_cas_commit() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(strm_dir.join("A.strm"), "/mount/A.mkv").unwrap();
    std::fs::write(strm_dir.join("B.strm"), "/mount/B.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let cfg = AppConfig::default();
    let acc = make_test_sa_account("acc_defer", "proj-defer", true);
    let drive = DriveRecord {
        drive_id: "drv_defer".into(),
        drive_name: "DeferDrive".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 2,
    };
    let task = SyncTask {
        id: "task_defer".into(),
        name: "DeferTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/DeferDrive/Movies".into(),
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
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.1,
        last_run_at: None,
        last_status: String::new(),
    };
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f1".into(),
            is_dir: false,
            old_path: Some("/DeferDrive/Movies/A.mkv".into()),
            new_path: None,
            old_parent_id: "dir_m".into(),
            old_name: "A.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f2".into(),
            is_dir: false,
            old_path: Some("/DeferDrive/Movies/B.mkv".into()),
            new_path: None,
            old_parent_id: "dir_m".into(),
            old_name: "B.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];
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
    let cb_before = parse_cb(&handle.render(), "incremental", "count");

    let overlay = Arc::new(StagedTreeOverlay::default());
    let mut cached_pool = None;
    let (stats, _, maybe_batch, _) = coord
        .apply_changes_to_task_with_pool(
            &task,
            &acc,
            &drive,
            &changes,
            &overlay,
            &cfg,
            "RealtimeWebhook",
            false,
            &mut cached_pool,
        )
        .await
        .unwrap();
    assert!(stats.circuit_breaker_triggered);
    assert!(maybe_batch.is_some());
    assert!(
        db.list_pending_approvals().await.unwrap().is_empty(),
        "apply_changes_to_task_with_pool must NOT persist PendingApprovalBatch before Step 10 CAS check"
    );
    let cb_after = parse_cb(&handle.render(), "incremental", "count");
    assert!(
        cb_after - cb_before >= 1.0,
        "expected incremental count breaker counter to increment (before={}, after={})",
        cb_before,
        cb_after
    );
}

#[tokio::test]
async fn test_incremental_rclone_and_alist_overlap_in_barrier_and_deferred_paths() {
    use axum::{http::StatusCode, routing::post, Router};

    let _tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&_tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let alist_hits = Arc::new(AtomicUsize::new(0));
    let both_in_flight = Arc::new(AtomicUsize::new(0));
    let max_combined_in_flight = Arc::new(AtomicUsize::new(0));

    let rc_hits_c = rclone_hits.clone();
    let rc_cur = both_in_flight.clone();
    let rc_max = max_combined_in_flight.clone();
    let rc_app = Router::new().route(
        "/vfs/refresh",
        post(move || {
            let h = rc_hits_c.clone();
            let cur = rc_cur.clone();
            let mx = rc_max.clone();
            async move {
                let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                mx.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(200)).await;
                cur.fetch_sub(1, Ordering::SeqCst);
                h.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    let rc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rc_addr = rc_listener.local_addr().unwrap();
    let rc_handle = tokio::spawn(async move {
        let _ = axum::serve(rc_listener, rc_app).await;
    });

    let al_hits_c = alist_hits.clone();
    let al_cur = both_in_flight.clone();
    let al_max = max_combined_in_flight.clone();
    let al_app = Router::new().route(
        "/api/fs/list",
        post(move || {
            let h = al_hits_c.clone();
            let cur = al_cur.clone();
            let mx = al_max.clone();
            async move {
                let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                mx.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(400)).await;
                cur.fetch_sub(1, Ordering::SeqCst);
                h.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    let al_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let al_addr = al_listener.local_addr().unwrap();
    let al_handle = tokio::spawn(async move {
        let _ = axum::serve(al_listener, al_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 1;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".into(),
        name: "RC-Barrier".into(),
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
    cfg.alist_targets.push(AlistTarget {
        id: "al1".into(),
        name: "AL-Barrier".into(),
        enabled: true,
        host: format!("http://{}", al_addr),
        token: String::new(),
        timeout_seconds: 15,
        regex_mappings: vec![],
        mappings: vec![],
    });

    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Overlap (2026)/Overlap.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];
    let alist_paths = vec![("/Movies/Overlap (2026)/Overlap.mkv".to_string(), false)];

    // 1. Barrier path: hold drive_incremental_locks while drive_locks remains free,
    //    and verify Rclone (180ms + 1000ms wait) overlaps with AList (350ms).
    let inc_lock = coord.incremental_lock_for_drive("drv_overlap");
    let inc_guard = inc_lock.lock().await;
    assert!(coord
        .incremental_lock_for_drive("drv_overlap")
        .try_lock()
        .is_err());
    assert!(coord.lock_for_drive("drv_overlap").try_lock().is_ok());

    tokio::time::timeout(
        Duration::from_secs(10),
        coord.dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, true, None),
    )
    .await
    .expect("barrier refresh dispatch should complete well within timeout")
    .unwrap();
    drop(inc_guard);

    assert_eq!(rclone_hits.load(Ordering::SeqCst), 1);
    assert_eq!(alist_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        max_combined_in_flight.load(Ordering::SeqCst),
        2,
        "barrier path must run notify_rclone and notify_alist concurrently"
    );

    // Deferred path: verify Rclone and AList overlap without rclone_wait_seconds.
    max_combined_in_flight.store(0, Ordering::SeqCst);
    tokio::time::timeout(
        Duration::from_secs(10),
        coord.dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, false, None),
    )
    .await
    .expect("deferred refresh dispatch should complete well within timeout")
    .unwrap();

    rc_handle.abort();
    al_handle.abort();

    assert_eq!(rclone_hits.load(Ordering::SeqCst), 2);
    assert_eq!(alist_hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        max_combined_in_flight.load(Ordering::SeqCst),
        2,
        "deferred path must run notify_rclone and notify_alist concurrently"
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
async fn test_watch_renewal_logs_and_records_metrics_on_db_error_api_error_and_success() {
    use axum::{http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::AtomicBool;

    let metrics_handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let err_key = r#"strmflow_watch_renewals_total{outcome="error"}"#;
    let ok_key = r#"strmflow_watch_renewals_total{outcome="renewed"}"#;

    let fail_watch = Arc::new(AtomicBool::new(true));
    let fail_watch_srv = Arc::clone(&fail_watch);
    let renewed_exp = (Utc::now().timestamp() + 6 * 86400) * 1000;
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "test-watch-token",
                    "expires_in": 3600
                }))
            }),
        )
        .route(
            "/drive/v3/changes/watch",
            post(move || {
                let fail = fail_watch_srv.load(Ordering::SeqCst);
                async move {
                    if fail {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({"error": {"message": "watch api failed"}})),
                        )
                    } else {
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "resourceId": "res_renewed_unit",
                                "expiration": renewed_exp.to_string()
                            })),
                        )
                    }
                }
            }),
        )
        .route("/drive/v3/channels/stop", post(|| async { StatusCode::OK }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _srv_guard = AbortOnDrop(srv_handle);

    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("watch_metrics.db");
    let db = Database::open(&db_path).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 20.0, &base_url, &base_url).unwrap();
    hub.seed_test_access_token("acc_watch_u", "test-watch-token");
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let acc = make_test_sa_account("acc_watch_u", "test-project", true);
    db.upsert_account(&acc).await.unwrap();
    let expiring_ms = (Utc::now().timestamp() + 3600) * 1000;
    let drive = DriveRecord {
        drive_id: "drv_watch_u".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "WatchUnitDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_w1".into(),
        watch_channel_id: "ch_old_u".into(),
        watch_resource_id: "res_old_u".into(),
        watch_expiration: Some(expiring_ms),
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    // Missing drive record -> error metric + ERROR log.
    let err_before = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_missing_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before);
    assert!(coord.log_ring.lock().iter().any(|e| e.level == "ERROR"
        && e.scope == "WatchRenew"
        && e.message.contains("drv_missing_u")));

    // Google Drive API error -> error metric + ERROR log.
    let err_before_api = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_api);
    assert!(coord.log_ring.lock().iter().any(|e| e.level == "ERROR"
        && e.scope == "WatchRenew"
        && e.message.contains("续期注册失败")));

    // Successful renewal -> renewed metric + SUCCESS log.
    fail_watch.store(false, Ordering::SeqCst);
    let ok_before = parse_prometheus_counter(&metrics_handle.render(), ok_key);
    assert!(
        crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), ok_key) > ok_before);

    // DB read error (dropped gd_drives table on isolated DB) -> error metric + ERROR log.
    let bad_tmp = tempfile::TempDir::new().unwrap();
    let bad_db_path = bad_tmp.path().join("watch_bad_read.db");
    let bad_db = Database::open(&bad_db_path).unwrap();
    {
        let conn = rusqlite::Connection::open(&bad_db_path).unwrap();
        conn.execute_batch("DROP TABLE gd_drives;").unwrap();
    }
    let bad_coord = SyncCoordinator::new(
        bad_db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let err_before_db = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &bad_coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_db);
    assert!(bad_coord
        .log_ring
        .lock()
        .iter()
        .any(|e| e.level == "ERROR" && e.scope == "WatchRenew"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_sync_wrapper_records_early_error_cancelled_and_skips_dry_run() {
    let metrics_handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let err_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="error"}"#;
    let cancel_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="cancelled"}"#;

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp.path().join("inc_metrics.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Early DB error (missing drive) records outcome="error".
    // Exact-equality and dry-run non-increment checks live in `tests/metrics_boundaries.rs`.
    let err_before = parse_prometheus_counter(&metrics_handle.render(), err_key);
    let missing_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            false,
            None,
            None,
        )
        .await;
    assert!(missing_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before);
    // Dry-run early error still returns an error; exact non-increment is verified in isolation.
    let dry_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            true,
            None,
            None,
        )
        .await;
    assert!(dry_res.is_err());

    // Cancelled before start records outcome="cancelled".
    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();
    let cancel_before = parse_prometheus_counter(&metrics_handle.render(), cancel_key);
    let cancel_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            false,
            None,
            Some(&ctrl),
        )
        .await;
    assert!(cancel_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), cancel_key) > cancel_before);

    // Mount guard early return (Ok with non-empty errors) records outcome="error".
    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_missing".into(),
        name: "MissingSentinel".into(),
        enabled: true,
        sign_file: tmp
            .path()
            .join("nonexistent_sentinel_file")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_sa_account("acc_mg", "proj-mg", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_mg".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MountGuardDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_mg".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.mount_check_group_id = "mg_missing".into();
    db.upsert_task(&task).await.unwrap();

    let err_before_mg = parse_prometheus_counter(&metrics_handle.render(), err_key);
    let mg_reports = coord
        .run_drive_incremental_sync_with_job("drv_mg", "ManualIncremental", false, None, None)
        .await
        .expect("mount guard returns Ok with error report");
    assert!(!mg_reports.is_empty() && !mg_reports[0].errors.is_empty());
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_mg);
}

#[tokio::test(flavor = "current_thread")]
async fn test_apply_changes_to_task_with_pool_snapshot_offloads_path_validation() {
    use std::sync::atomic::{AtomicBool, AtomicU64};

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

    let stop = Arc::new(AtomicBool::new(false));
    let ticks = Arc::new(AtomicUsize::new(0));
    let max_gap_ms = Arc::new(AtomicU64::new(0));
    let stop_c = Arc::clone(&stop);
    let ticks_c = Arc::clone(&ticks);
    let max_gap_c = Arc::clone(&max_gap_ms);

    let timer_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last = Instant::now();
        while !stop_c.load(Ordering::Relaxed) {
            interval.tick().await;
            let now = Instant::now();
            let gap = now.duration_since(last).as_millis() as u64;
            last = now;
            ticks_c.fetch_add(1, Ordering::Relaxed);
            max_gap_c.fetch_max(gap, Ordering::Relaxed);
        }
    });

    tokio::time::sleep(Duration::from_millis(15)).await;
    let ticks_before = ticks.load(Ordering::Relaxed);

    let snapshot = crate::engine::overlay::IncrementalApplySnapshot::default();
    let mut cached_read_pool: Option<ResolvedReadPool> = None;
    let (stats, _, _, _) = coord
        .apply_changes_to_task_with_pool_snapshot(
            &task,
            &acc,
            &drive,
            &changes,
            &snapshot,
            &cfg,
            "TestOffload",
            false,
            &mut cached_read_pool,
            None,
            None,
        )
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(15)).await;
    let ticks_after = ticks.load(Ordering::Relaxed);
    stop.store(true, Ordering::Relaxed);
    let _ = timer_handle.await;

    assert_eq!(stats.strm_created, 200);
    assert!(stats.errors.is_empty());
    assert!(
        ticks_after > ticks_before,
        "concurrent timer must continue ticking on current_thread runtime during apply_changes_to_task_with_pool_snapshot"
    );
    assert!(
        max_gap_ms.load(Ordering::Relaxed) < 250,
        "timer gap too high ({} ms), indicating blocking path validation on Tokio worker",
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_batched_meta_uploads_pooled_outside_strm_dir_locks_and_committed() {
    use axum::{
        extract::{Path as AxumPath, State},
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct UploadMockState {
        in_flight: Arc<AtomicUsize>,
        max_in_flight: Arc<AtomicUsize>,
        uploaded_ids: Arc<parking_lot::Mutex<Vec<String>>>,
        peak_in_flight_tx: tokio::sync::watch::Sender<usize>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (peak_in_flight_tx, mut peak_in_flight_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let mock_state = UploadMockState {
        in_flight: Arc::new(AtomicUsize::new(0)),
        max_in_flight: Arc::new(AtomicUsize::new(0)),
        uploaded_ids: Arc::new(parking_lot::Mutex::new(Vec::new())),
        peak_in_flight_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_batch_up.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_up");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Write 4 local .nfo files with current mtime (much newer than cloud modifiedTime 2020-01-01).
    for i in 0..4 {
        std::fs::write(
            strm_dir.join(format!("Ep{:02}.nfo", i)),
            format!("<local_edit>{}</local_edit>", i),
        )
        .unwrap();
    }

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_up", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                let changes: Vec<_> = (0..4)
                    .map(|i| {
                        json!({
                            "fileId": format!("meta_up_{}", i),
                            "removed": false,
                            "file": {
                                "id": format!("meta_up_{}", i),
                                "name": format!("Ep{:02}.nfo", i),
                                "mimeType": "text/xml",
                                "parents": ["dir_up"],
                                "size": "16",
                                "md5Checksum": format!("old_cloud_md5_{}", i),
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        })
                    })
                    .collect();
                Json(json!({
                    "newStartPageToken": "tok_up_2",
                    "changes": changes
                }))
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            patch(
                |State(st): State<UploadMockState>, AxumPath(id): AxumPath<String>| async move {
                    let cur = st.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    let peak = st.max_in_flight.fetch_max(cur, Ordering::SeqCst).max(cur);
                    let _ = st.peak_in_flight_tx.send(peak);
                    let mut release_rx = st.release_rx.clone();
                    let _ = release_rx.wait_for(|&released| released).await;
                    st.in_flight.fetch_sub(1, Ordering::SeqCst);
                    st.uploaded_ids.lock().push(id.clone());
                    let idx = id.trim_start_matches("meta_up_");
                    Json(json!({
                        "id": id,
                        "name": format!("Ep0{}.nfo", idx),
                        "parents": ["dir_up"],
                        "mimeType": "text/xml",
                        "size": "28",
                        "md5Checksum": format!("new_uploaded_md5_{}", idx),
                        "modifiedTime": "2026-01-02T00:00:00Z"
                    }))
                },
            ),
        )
        .with_state(mock_state.clone());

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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc1 = make_test_sa_account_with_token_uri("acc_up_1", format!("{}/token", base_url));
    let acc2 = make_test_sa_account_with_token_uri("acc_up_2", format!("{}/token", base_url));
    db.upsert_account(&acc1).await.unwrap();
    db.upsert_account(&acc2).await.unwrap();

    let pool = AccountPool {
        id: "pool_up".into(),
        name: "UploadPool".into(),
        description: String::new(),
        account_ids: vec![acc1.id.clone(), acc2.id.clone()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_up".into(),
        account_id: acc1.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UpDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_up_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_up".into(),
            drive_id: "drv_inc_up".into(),
            parent_id: "drv_inc_up".into(),
            name: "Shows".into(),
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

    let mut task = make_test_meta_task("drv_inc_up", &strm_dir, &mount_dir);
    task.id = "task_inc_up".into();
    task.cloud_monitor_path = "/UpDrive/Shows".into();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.meta_upload_streams = 4;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_up", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(
        Duration::from_secs(5),
        peak_in_flight_rx.wait_for(|&peak| peak >= 2),
    )
    .await
    .expect("incremental sync must enter concurrent pooled metadata uploads")
    .unwrap();

    // `strm_dir_locks` must be free during batched incremental metadata uploads.
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released before batched incremental metadata uploads"
    );
    assert!(
        mock_state.max_in_flight.load(Ordering::SeqCst) >= 2,
        "expected pooled concurrent metadata uploads (max_in_flight >= 2), got {}",
        mock_state.max_in_flight.load(Ordering::SeqCst)
    );

    let _ = release_tx.send(true);
    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must complete after upload barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_uploaded, 4);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert_eq!(mock_state.uploaded_ids.lock().len(), 4);

    // Verify commit_incremental_batch_cas committed uploaded CloudNode MD5s and advanced cursor.
    let updated_drive = db.get_drive("drv_inc_up").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_up_2");
    let nodes = db.list_all_drive_nodes("drv_inc_up").await.unwrap();
    for i in 0..4 {
        let fid = format!("meta_up_{}", i);
        let node = nodes
            .iter()
            .find(|n| n.id == fid)
            .expect("uploaded metadata node must be committed to SQLite");
        assert_eq!(node.md5_checksum, format!("new_uploaded_md5_{}", i));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cancel_during_deferred_meta_download_preserves_cursor() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelDlState {
        entered_tx: tokio::sync::watch::Sender<bool>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);
    let mock_state = CancelDlState {
        entered_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cancel_dl.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_dl");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cdl", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_cdl_2",
                    "changes": [{
                        "fileId": "meta_dl_cancel",
                        "removed": false,
                        "file": {
                            "id": "meta_dl_cancel",
                            "name": "MovieA.nfo",
                            "mimeType": "text/xml",
                            "parents": ["dir_cdl"],
                            "size": "16",
                            "md5Checksum": "md5_cdl_1",
                            "modifiedTime": "2026-01-02T00:00:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        )
        .route(
            "/drive/v3/files/meta_dl_cancel",
            get(|State(st): State<CancelDlState>| async move {
                let _ = st.entered_tx.send(true);
                let mut rx = st.release_rx.clone();
                let _ = rx.wait_for(|&v| v).await;
                "<downloaded_nfo/>"
            }),
        )
        .with_state(mock_state);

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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cdl", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_cancel_dl".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelDlDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_cdl_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_cdl".into(),
            drive_id: "drv_cancel_dl".into(),
            parent_id: "drv_cancel_dl".into(),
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

    let mut task = make_test_meta_task("drv_cancel_dl", &strm_dir, &mount_dir);
    task.id = "task_cancel_dl".into();
    task.cloud_monitor_path = "/CancelDlDrive/Movies".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_cancel_dl", "ManualIncremental", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach deferred metadata download")
        .unwrap();

    let jobs = coord.list_active_jobs();
    assert!(
        jobs.iter().any(|j| j.target_id == "drv_cancel_dl"),
        "standalone incremental job must be registered"
    );
    assert_eq!(coord.cancel_all_active_jobs(), 1);
    let _ = release_tx.send(true);

    let res = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("cancelled incremental sync must terminate promptly")
        .unwrap();
    assert!(
        res.is_err(),
        "cancelling during deferred metadata download must return Err, got {:?}",
        res
    );

    let drive_after = db.get_drive("drv_cancel_dl").await.unwrap().unwrap();
    assert_eq!(
        drive_after.start_page_token, "tok_cdl_1",
        "start_page_token must not advance when deferred metadata download is cancelled"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cancel_during_deferred_meta_upload_preserves_cursor() {
    use axum::{
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelUpState {
        entered_tx: tokio::sync::watch::Sender<bool>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);
    let mock_state = CancelUpState {
        entered_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cancel_up.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_up");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(strm_dir.join("Ep01.nfo"), "<local_newer/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cup", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_cup_2",
                    "changes": [{
                        "fileId": "meta_up_cancel",
                        "removed": false,
                        "file": {
                            "id": "meta_up_cancel",
                            "name": "Ep01.nfo",
                            "mimeType": "text/xml",
                            "parents": ["dir_cup"],
                            "size": "14",
                            "md5Checksum": "old_cloud_md5",
                            "modifiedTime": "2020-01-01T00:00:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        )
        .route(
            "/upload/drive/v3/files/meta_up_cancel",
            patch(|State(st): State<CancelUpState>| async move {
                let _ = st.entered_tx.send(true);
                let mut rx = st.release_rx.clone();
                let _ = rx.wait_for(|&v| v).await;
                Json(json!({
                    "id": "meta_up_cancel",
                    "name": "Ep01.nfo",
                    "parents": ["dir_cup"],
                    "mimeType": "text/xml",
                    "size": "14",
                    "md5Checksum": "new_uploaded_md5",
                    "modifiedTime": "2026-01-02T00:00:00Z"
                }))
            }),
        )
        .with_state(mock_state);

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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cup", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_cancel_up".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelUpDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_cup_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_cup".into(),
            drive_id: "drv_cancel_up".into(),
            parent_id: "drv_cancel_up".into(),
            name: "Shows".into(),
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

    let mut task = make_test_meta_task("drv_cancel_up", &strm_dir, &mount_dir);
    task.id = "task_cancel_up".into();
    task.cloud_monitor_path = "/CancelUpDrive/Shows".into();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_cancel_up", "ManualIncremental", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach deferred metadata upload")
        .unwrap();

    let jobs = coord.list_active_jobs();
    assert!(
        jobs.iter().any(|j| j.target_id == "drv_cancel_up"),
        "standalone incremental job must be registered"
    );
    assert_eq!(coord.cancel_all_active_jobs(), 1);
    let _ = release_tx.send(true);

    let res = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("cancelled incremental sync must terminate promptly")
        .unwrap();
    assert!(
        res.is_err(),
        "cancelling during deferred metadata upload must return Err, got {:?}",
        res
    );

    let drive_after = db.get_drive("drv_cancel_up").await.unwrap().unwrap();
    assert_eq!(
        drive_after.start_page_token, "tok_cup_1",
        "start_page_token must not advance when deferred metadata upload is cancelled"
    );
}

#[tokio::test]
async fn test_incremental_cancel_stops_backfill_rclone_barrier_and_meta_downloads_without_advancing_token(
) {
    use axum::{
        extract::Path as AxumPath,
        routing::{get, post},
        Json, Router,
    };

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db = Database::open(&tmp_dir.join("inc_cancel.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_inc_c".into(),
        name: "IncCancelAcc".into(),
        email: "incc@test.local".into(),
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

    let make_drive = |id: &str, name: &str| DriveRecord {
        drive_id: id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_init".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&make_drive("drv_bf", "BfDrive"))
        .await
        .unwrap();
    db.upsert_drive(&make_drive("drv_rc", "RcDrive"))
        .await
        .unwrap();
    db.upsert_drive(&make_drive("drv_meta", "MetaDrive"))
        .await
        .unwrap();

    let make_task = |id: &str,
                     drive_id: &str,
                     cloud_path: &str,
                     meta_source: MetaDownloadSource,
                     download_meta: bool| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: cloud_path.into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 1,
        meta_download_cap: 1,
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
        download_missing_meta: download_meta,
        meta_download_source: meta_source,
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
    db.upsert_task(&make_task(
        "t_rc",
        "drv_rc",
        "/RcDrive",
        MetaDownloadSource::LocalMount,
        true,
    ))
    .await
    .unwrap();
    db.upsert_task(&make_task(
        "t_meta",
        "drv_meta",
        "/MetaDrive",
        MetaDownloadSource::DriveApi,
        true,
    ))
    .await
    .unwrap();

    let backfill_hit = Arc::new(tokio::sync::Notify::new());
    let meta_dl_hit = Arc::new(tokio::sync::Notify::new());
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

    let bf_hit_srv = Arc::clone(&backfill_hit);
    let meta_hit_srv = Arc::clone(&meta_dl_hit);
    let gd_app =
        Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "mock_inc_token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(
                    |axum::extract::Query(params): axum::extract::Query<
                        HashMap<String, String>,
                    >| async move {
                        let did = params.get("driveId").cloned().unwrap_or_default();
                        let changes = match did.as_str() {
                            "drv_bf" => serde_json::json!([{
                                "fileId": "child_bf",
                                "removed": false,
                                "file": {
                                    "id": "child_bf",
                                    "name": "Orphan.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["missing_parent_bf"],
                                    "size": "1048576",
                                    "md5Checksum": "mbf",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            "drv_rc" => serde_json::json!([{
                                "fileId": "vid_rc",
                                "removed": false,
                                "file": {
                                    "id": "vid_rc",
                                    "name": "Barrier.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_rc"],
                                    "size": "1048576",
                                    "md5Checksum": "mrc",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            "drv_meta" => serde_json::json!([{
                                "fileId": "nfo_meta",
                                "removed": false,
                                "file": {
                                    "id": "nfo_meta",
                                    "name": "movie.nfo",
                                    "mimeType": "application/xml",
                                    "parents": ["drv_meta"],
                                    "size": "512",
                                    "md5Checksum": "mmeta",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            _ => serde_json::json!([]),
                        };
                        Json(serde_json::json!({
                            "newStartPageToken": "tok_advanced",
                            "changes": changes
                        }))
                    },
                ),
            )
            .route(
                "/drive/v3/files/:file_id",
                get(move |AxumPath(file_id): AxumPath<String>| {
                    let bf_n = Arc::clone(&bf_hit_srv);
                    let meta_n = Arc::clone(&meta_hit_srv);
                    async move {
                        if file_id == "missing_parent_bf" {
                            bf_n.notify_one();
                            tokio::time::sleep(Duration::from_secs(10)).await;
                        } else if file_id == "nfo_meta" {
                            meta_n.notify_one();
                            tokio::time::sleep(Duration::from_secs(10)).await;
                        }
                        Json(serde_json::json!({
                            "id": file_id,
                            "name": "SlowNode",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_bf"],
                            "trashed": false
                        }))
                    }
                }),
            );
    let gd_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gd_addr = gd_listener.local_addr().unwrap();
    let gd_base = format!("http://{}", gd_addr);
    let gd_srv = tokio::spawn(async move {
        let _ = axum::serve(gd_listener, gd_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 30;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_inc".into(),
        name: "MockRcloneInc".into(),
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

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 50.0, &gd_base, &gd_base).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .auth()
        .seed_access_token(&acc.id, "mock_inc_token");

    // Cancel a manual drive_inc job during backfill_missing_ancestors.
    let coord_bf = coord.clone();
    let bf_handle = tokio::spawn(async move {
        coord_bf
            .run_drive_incremental_sync("drv_bf", "ManualIncremental", false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), backfill_hit.notified())
        .await
        .expect("backfill_missing_ancestors should request missing_parent_bf");
    let bf_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "drive_inc" && j.target_id == "drv_bf")
        .expect("ManualIncremental must register active drive_inc job");
    assert!(bf_job.can_cancel);
    let bf_cancel_t0 = Instant::now();
    coord.cancel_job(&bf_job.id).unwrap();
    let bf_res = tokio::time::timeout(Duration::from_secs(2), bf_handle)
        .await
        .expect("backfill_missing_ancestors must exit promptly on cancel")
        .unwrap();
    assert!(bf_res.is_err());
    assert!(bf_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_bf")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    // Cancel via parent JobControl during dispatch_rclone_and_alist_refresh (sync_barrier = true).
    let mut rc_log_rx = coord.log_tx.subscribe();
    let rc_ctrl = Arc::new(JobControl::new());
    let coord_rc = coord.clone();
    let rc_ctrl_bg = Arc::clone(&rc_ctrl);
    let rc_handle = tokio::spawn(async move {
        coord_rc
            .run_drive_incremental_sync_with_control(
                "drv_rc",
                "WorkflowIncremental",
                false,
                Some(&rc_ctrl_bg),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), rclone_hit.notified())
        .await
        .expect("incremental sync should reach sync Rclone barrier");
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match rc_log_rx.recv().await {
                Ok(ev) if ev.scope == "Rclone" => break,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    panic!("log channel closed before Rclone barrier log was emitted")
                }
            }
        }
    })
    .await
    .expect("incremental sync should emit Rclone log immediately before sleep_cancellable");
    let rc_cancel_t0 = Instant::now();
    rc_ctrl.cancel();
    let rc_res = tokio::time::timeout(Duration::from_secs(2), rc_handle)
        .await
        .expect("sync Rclone barrier sleep must exit promptly on cancel")
        .unwrap();
    assert!(rc_res.is_err());
    assert!(rc_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_rc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    // Cancel via parent JobControl during flush_pending_meta_downloads.
    cfg.rclone_targets.clear();
    cfg.server.rclone_wait_seconds = 0;
    db.save_config(&cfg).await.unwrap();
    let meta_ctrl = Arc::new(JobControl::new());
    let coord_meta = coord.clone();
    let meta_ctrl_bg = Arc::clone(&meta_ctrl);
    let meta_handle = tokio::spawn(async move {
        coord_meta
            .run_drive_incremental_sync_with_control(
                "drv_meta",
                "ManualIncremental",
                false,
                Some(&meta_ctrl_bg),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), meta_dl_hit.notified())
        .await
        .expect("flush_pending_meta_downloads should start downloading nfo_meta");
    let meta_cancel_t0 = Instant::now();
    meta_ctrl.cancel();
    let meta_res = tokio::time::timeout(Duration::from_secs(2), meta_handle)
        .await
        .expect("flush_pending_meta_downloads must exit promptly on cancel")
        .unwrap();
    assert!(meta_res.is_err());
    assert!(meta_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_meta")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    rc_srv.abort();
    gd_srv.abort();
    coord.shutdown_log_writer().await;
}

fn make_hardening_test_fixture(
    tag: &str,
    strm_dir: &std::path::Path,
) -> (GoogleAccount, DriveRecord, SyncTask) {
    let acc = GoogleAccount {
        id: format!("acc_{}", tag),
        name: "Acc".into(),
        email: format!("{}@example.com", tag),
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
        drive_id: format!("drv_{}", tag),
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
        total_nodes: 25,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let task = SyncTask {
        id: format!("task_{}", tag),
        name: format!("Task_{}", tag),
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
        strm_exts: ".mkv,.m2ts".into(),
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
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.50,
        last_run_at: None,
        last_status: String::new(),
    };
    (acc, drive, task)
}

#[tokio::test]
async fn test_apply_changes_to_task_overlapping_roots_count_existing_strms_once() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("overlap.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("overlap", &strm_dir);
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/MediaDrive/ShowA".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: "ShowA".into(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/MediaDrive/ShowB".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
    ];
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let changes: Vec<ResolvedCloudChange> = (1..=25)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_ov_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();

    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(
        stats.circuit_breaker_triggered,
        "overlapping parent/child strm roots must not double-count existing files and bypass wipeout guard"
    );
    assert_eq!(stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep01.strm").exists());
    assert!(show_a_dir.join("Ep25.strm").exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_apply_changes_to_task_excluded_and_bdmv_creates_do_not_offset_deletes() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("offset.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("offset", &strm_dir);
    task.exclude_keywords = "sample;trailer".into();
    task.skip_bdmv_fragments = true;
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let mut changes: Vec<ResolvedCloudChange> = (1..=25)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_del_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();

    // Add excluded-keyword and BDMV fragment candidates that cannot produce STRM files.
    for i in 1..=10 {
        let name = format!("sample_{:02}.mkv", i);
        changes.push(ResolvedCloudChange {
            file_id: format!("f_ex_{}", i),
            is_dir: false,
            old_path: None,
            new_path: Some(format!("/MediaDrive/ShowA/{}", name)),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: format!("f_ex_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_show".into(),
                name,
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "abc".into(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        });
    }
    for i in 1..=10 {
        let name = format!("{:05}.m2ts", i);
        changes.push(ResolvedCloudChange {
            file_id: format!("f_bdmv_{}", i),
            is_dir: false,
            old_path: None,
            new_path: Some(format!("/MediaDrive/ShowA/BDMV/STREAM/{}", name)),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: format!("f_bdmv_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_stream".into(),
                name,
                mime_type: "video/mp2t".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "def".into(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        });
    }

    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(
        stats.circuit_breaker_triggered,
        "excluded keyword and BDMV fragment create candidates must not offset planned deletes"
    );
    assert_eq!(stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep01.strm").exists());
    assert!(show_a_dir.join("Ep25.strm").exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_apply_changes_to_task_rolling_delete_window_catches_drip_deletions() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("drip.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("drip", &strm_dir);
    task.max_delete_count = 15;
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let mk_del = |i: usize| ResolvedCloudChange {
        file_id: format!("f_drip_{}", i),
        is_dir: false,
        old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
        new_path: None,
        old_name: format!("Ep{:02}.mkv", i),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };

    let first_batch: Vec<ResolvedCloudChange> = (1..=10).map(mk_del).collect();

    // Dry run must neither delete files nor record deletes into the rolling window.
    let (dry_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &first_batch,
            &overlay,
            &cfg,
            "inc",
            true,
        )
        .await
        .unwrap();
    assert!(!dry_stats.circuit_breaker_triggered);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 0);
    assert!(show_a_dir.join("Ep01.strm").exists());

    // First real batch of 10 deletes succeeds and is recorded in the rolling window.
    let (batch1_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &first_batch,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(!batch1_stats.circuit_breaker_triggered);
    assert_eq!(batch1_stats.strm_deleted, 10);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Addition-only batch has zero net deletes and must not trip the rolling window.
    let add_only = ResolvedCloudChange {
        file_id: "f_extra".into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/MediaDrive/ShowA/Extra.mkv".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: "f_extra".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "Extra.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "abc".into(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };
    let (add_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &[add_only],
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(!add_stats.circuit_breaker_triggered);
    assert_eq!(add_stats.strm_created, 1);

    // Rename-only batch has zero net deletes and must not trigger or add to the rolling window.
    let rename_batch = vec![ResolvedCloudChange {
        file_id: "f_extra".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/Extra.mkv".into()),
        new_path: Some("/MediaDrive/ShowA/ExtraRenamed.mkv".into()),
        old_name: "Extra.mkv".into(),
        old_parent_id: "p_show".into(),
        old_md5: "abc".into(),
        old_size: 1024 * 1024 * 100,
        new_node: Some(CloudNode {
            id: "f_extra".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "ExtraRenamed.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "abc".into(),
            modified_time: 101,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    }];
    let (rename_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &rename_batch,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(!rename_stats.circuit_breaker_triggered);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Second real delete batch of 6 brings the 15-minute window to 16 (> max_delete_count 15).
    let second_batch: Vec<ResolvedCloudChange> = (11..=16).map(mk_del).collect();
    let (batch2_stats, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &second_batch,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert!(
        batch2_stats.circuit_breaker_triggered,
        "cumulative drip deletions within 15 minutes must trigger circuit breaker"
    );
    assert_eq!(batch2_stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep11.strm").exists());
    assert!(show_a_dir.join("Ep16.strm").exists());
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        10,
        "blocked delete batch must not be recorded in the rolling window"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_incremental_circuit_breaker_defers_deleted_and_moved_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("inc_meta_guard.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("Show");
    std::fs::create_dir_all(&show_dir).unwrap();

    let ep1_strm = show_dir.join("Ep01.strm");
    let ep2_strm = show_dir.join("Ep02.strm");
    let del_nfo = show_dir.join("Ep01.nfo");
    let moved_jpg = show_dir.join("poster.jpg");
    std::fs::write(&ep1_strm, "/mnt/Show/Ep01.mkv").unwrap();
    std::fs::write(&ep2_strm, "/mnt/Show/Ep02.mkv").unwrap();
    std::fs::write(&del_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&moved_jpg, b"jpg-bytes").unwrap();

    let drive = DriveRecord {
        drive_id: "drv_meta_cb".into(),
        account_id: "acc_meta_cb".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MetaCbDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "root_meta_cb".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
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
    db.refresh_drive_stats_and_token(&drive.drive_id, "100")
        .await
        .unwrap();
    let acc = make_test_sa_account("acc_meta_cb", "proj_meta_cb", true);
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_inc_meta_cb".into();
    task.name = "IncMetaCb".into();
    task.cloud_monitor_path = "/MetaCbDrive/Shows".into();
    task.cloud_monitor_folder_id = "root_meta_cb".into();
    task.download_missing_meta = false;
    task.meta_exts = ".nfo;.jpg;.srt".into();
    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.clean_empty_folders = false;
    task.direct_folder_delete_fastpath = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 1;
    task.max_delete_ratio = 0.5;
    db.upsert_task(&task).await.unwrap();

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_ep1".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep01.mkv".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep01.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_ep2".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep02.mkv".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep02.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_nfo".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep01.nfo".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep01.nfo".into(),
            old_md5: String::new(),
            old_size: 16,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_jpg".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/poster.jpg".into()),
            new_path: Some("/MetaCbDrive/Shows/Show/poster_renamed.jpg".into()),
            old_parent_id: "p_show".into(),
            old_name: "poster.jpg".into(),
            old_md5: String::new(),
            old_size: 9,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];

    let overlay = StagedTreeOverlay::default();
    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();

    assert!(stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 0);
    assert_eq!(stats.meta_deleted_or_gc, 0);
    assert!(ep1_strm.exists());
    assert!(ep2_strm.exists());
    assert!(
        del_nfo.exists(),
        "deleted cloud metadata must remain on disk when circuit breaker triggers"
    );
    assert!(
        moved_jpg.exists(),
        "moved cloud metadata old location must remain on disk when circuit breaker triggers"
    );

    let batch_id = stats
        .pending_approval_id
        .expect("pending approval batch id must be recorded");
    let batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("pending approval batch must be persisted");
    assert_eq!(batch.delete_strm_paths.len(), 2);
    assert!(batch
        .delete_meta_paths
        .contains(&del_nfo.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&moved_jpg.to_string_lossy().to_string()));

    let approved = coord.approve_pending_batch(&batch_id).await.unwrap();
    assert_eq!(approved.strm_deleted, 2);
    assert_eq!(approved.meta_deleted_or_gc, 2);
    assert!(!ep1_strm.exists());
    assert!(!ep2_strm.exists());
    assert!(!del_nfo.exists());
    assert!(!moved_jpg.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_incremental_backlog_overflow_defers_window_token_until_all_tasks_reconcile() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };

    async fn run_case(fail_task_b_mount: bool) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_inc_overflow_defer_{}_{}",
            fail_task_b_mount,
            Uuid::new_v4().simple()
        ));
        let strm_a = tmp_dir.join("strm_a");
        let strm_b = tmp_dir.join("strm_b");
        let mount_a = tmp_dir.join("mount_a");
        let mount_b = tmp_dir.join("mount_b");
        std::fs::create_dir_all(&strm_a).unwrap();
        std::fs::create_dir_all(&strm_b).unwrap();
        std::fs::create_dir_all(&mount_a).unwrap();
        std::fs::create_dir_all(&mount_b).unwrap();

        let db_dir = tmp_dir.join("db_data");
        std::fs::create_dir_all(&db_dir).unwrap();
        let db = Database::open(&db_dir.join("test.db")).unwrap();
        if fail_task_b_mount {
            let mut cfg = AppConfig::default();
            cfg.mount_checks.push(CloudStatusRule {
                id: "mc_ov_b".into(),
                name: "BrokenOvB".into(),
                enabled: true,
                sign_file: tmp_dir
                    .join("missing_ov_sign.txt")
                    .to_string_lossy()
                    .to_string(),
                sign_file_url: String::new(),
            });
            db.save_config(&cfg).await.unwrap();
        }

        let acc = GoogleAccount {
            id: "acc_ov".into(),
            name: "AccOv".into(),
            email: "ov@test.local".into(),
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

        let drive_id = "drv_inc_ov";
        let drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "OverflowDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_old".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let mut task_a = make_test_meta_task(drive_id, &strm_a, &mount_a);
        task_a.id = "task_ov_a".into();
        task_a.name = "TaskOvA".into();
        task_a.cloud_monitor_path = "/OverflowDrive/LibA".into();
        task_a.cloud_monitor_folder_id = "dir_a".into();
        task_a.download_missing_meta = false;

        let mut task_b = make_test_meta_task(drive_id, &strm_b, &mount_b);
        task_b.id = "task_ov_b".into();
        task_b.name = "TaskOvB".into();
        task_b.cloud_monitor_path = "/OverflowDrive/LibB".into();
        task_b.cloud_monitor_folder_id = "dir_b".into();
        task_b.download_missing_meta = false;
        db.upsert_task(&task_a).await.unwrap();
        db.upsert_task(&task_b).await.unwrap();

        let page_counter = Arc::new(AtomicUsize::new(0));
        let page_counter_srv = page_counter.clone();
        let db_for_srv = db.clone();
        let task_b_for_srv = task_b.clone();
        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "tok_ov",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_ov_base" })) }),
            )
            .route(
                "/files",
                get(move || {
                    let db_req = db_for_srv.clone();
                    let mut tb = task_b_for_srv.clone();
                    async move {
                        if fail_task_b_mount {
                            // Simulate mount dropping mid-rebuild before post-rebuild reconciliation.
                            tb.mount_check_group_id = "mc_ov_b".into();
                            let _ = db_req.upsert_task(&tb).await;
                        }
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
                                    "id": "ep_a",
                                    "name": "OvA.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["dir_a"],
                                    "size": "20971520",
                                    "md5Checksum": "md5_ova",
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
                                    "id": "ep_b",
                                    "name": "OvB.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["dir_b"],
                                    "size": "20971520",
                                    "md5Checksum": "md5_ovb",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            ]
                        }))
                    }
                }),
            )
            .route(
                "/changes",
                get(move |Query(params): Query<HashMap<String, String>>| {
                    let ctr = page_counter_srv.clone();
                    async move {
                        let pt = params.get("pageToken").cloned().unwrap_or_default();
                        if pt == "tok_ov_base" {
                            return Json(serde_json::json!({
                                "newStartPageToken": "tok_ov_final",
                                "changes": [{
                                    "fileId": "ep_b_win",
                                    "removed": false,
                                    "file": {
                                        "id": "ep_b_win",
                                        "name": "OvWinB.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_b"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ovwb",
                                        "modifiedTime": "2026-01-01T00:01:00Z",
                                        "trashed": false
                                    }
                                }]
                            }));
                        }
                        let p = ctr.fetch_add(1, Ordering::SeqCst) + 1;
                        Json(serde_json::json!({
                            "nextPageToken": format!("ov_p_{}", p),
                            "changes": []
                        }))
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

        if !fail_task_b_mount {
            let reports = coord
                .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
                .await
                .unwrap();
            srv.abort();
            assert_eq!(reports.len(), 2);
            assert!(strm_a.join("OvA.strm").exists());
            assert!(strm_b.join("OvB.strm").exists());
            assert!(strm_b.join("OvWinB.strm").exists());
            let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(drv_after.start_page_token, "tok_ov_final");
        } else {
            srv.abort();
            let sign_path = mount_b.join("sign_drop_during_rebuild.txt");
            std::fs::write(&sign_path, b"ok").unwrap();
            let mut cfg = db.load_config().unwrap();
            cfg.mount_checks[0].sign_file = sign_path.to_string_lossy().to_string();
            db.save_config(&cfg).await.unwrap();
            task_b.mount_check_group_id = "mc_ov_b".into();
            db.upsert_task(&task_b).await.unwrap();

            let sign_srv = sign_path.clone();
            let ctr2 = Arc::new(AtomicUsize::new(0));
            let ctr2_srv = ctr2.clone();
            let app2 = Router::new()
                .route(
                    "/token",
                    post(|| async {
                        Json(serde_json::json!({
                            "access_token": "tok_ov2",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        }))
                    }),
                )
                .route(
                    "/changes/startPageToken",
                    get(|| async { Json(serde_json::json!({ "startPageToken": "tok_ov_base" })) }),
                )
                .route(
                    "/files",
                    get(move || {
                        let sp = sign_srv.clone();
                        async move {
                            let _ = std::fs::remove_file(&sp);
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
                                        "id": "ep_a",
                                        "name": "OvA.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_a"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ova",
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
                                        "id": "ep_b",
                                        "name": "OvB.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["dir_b"],
                                        "size": "20971520",
                                        "md5Checksum": "md5_ovb",
                                        "modifiedTime": "2026-01-01T00:00:00Z",
                                        "trashed": false
                                    }
                                ]
                            }))
                        }
                    }),
                )
                .route(
                    "/changes",
                    get(move |Query(params): Query<HashMap<String, String>>| {
                        let ctr = ctr2_srv.clone();
                        async move {
                            let pt = params.get("pageToken").cloned().unwrap_or_default();
                            if pt == "tok_ov_base" {
                                return Json(serde_json::json!({
                                    "newStartPageToken": "tok_ov_final",
                                    "changes": [{
                                        "fileId": "ep_b_win",
                                        "removed": false,
                                        "file": {
                                            "id": "ep_b_win",
                                            "name": "OvWinB.mkv",
                                            "mimeType": "video/x-matroska",
                                            "parents": ["dir_b"],
                                            "size": "20971520",
                                            "md5Checksum": "md5_ovwb",
                                            "modifiedTime": "2026-01-01T00:01:00Z",
                                            "trashed": false
                                        }
                                    }]
                                }));
                            }
                            let p = ctr.fetch_add(1, Ordering::SeqCst) + 1;
                            Json(serde_json::json!({
                                "nextPageToken": format!("ov_p2_{}", p),
                                "changes": []
                            }))
                        }
                    }),
                );
            let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr2 = listener2.local_addr().unwrap();
            let base2 = format!("http://{}", addr2);
            let srv2 = tokio::spawn(async move {
                let _ = axum::serve(listener2, app2).await;
            });
            coord
                .gdrive
                .set_test_token_uri_override(format!("{}/token", base2));
            coord.gdrive.set_test_drive_api_base(base2);

            let _ = coord
                .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
                .await
                .unwrap();
            srv2.abort();

            assert!(strm_a.join("OvA.strm").exists());
            assert!(!strm_b.join("OvB.strm").exists());
            let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(
                drv_after.start_page_token, "tok_ov_base",
                "overflow rebuild must keep pending_window_token deferred when any task fails"
            );
            assert!(
                db.get_node("ep_b_win").await.unwrap().is_none(),
                "deferred window change must remain uncommitted on task failure"
            );
        }

        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    run_case(false).await;
    run_case(true).await;
}

#[tokio::test]
async fn test_incremental_remove_file_failure_defers_token_preserves_db_and_recovers_on_retry() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_rm_fail_retry_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // On Unix/macOS, directories at file paths trigger EISDIR (retryable OS error); on Windows,
    // holding exclusive handles (`share_mode(0)`) triggers ERROR_SHARING_VIOLATION (os error 32).
    let blocked_strm = show_dir.join("DelTarget.strm");
    let blocked_meta = show_dir.join("del_meta.nfo");
    let blocked_moved_meta = show_dir.join("moved_old.nfo");
    #[cfg(not(windows))]
    {
        std::fs::create_dir_all(&blocked_strm).unwrap();
        std::fs::create_dir_all(&blocked_meta).unwrap();
        std::fs::create_dir_all(&blocked_moved_meta).unwrap();
    }
    #[cfg(windows)]
    let mut win_locks: Vec<std::fs::File> = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::write(&blocked_strm, b"/mnt/ShowA/DelTarget.mkv").unwrap();
        std::fs::write(&blocked_meta, b"<nfo/>").unwrap();
        std::fs::write(&blocked_moved_meta, b"<nfo/>").unwrap();
        [&blocked_strm, &blocked_meta, &blocked_moved_meta]
            .into_iter()
            .map(|p| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(p)
                    .unwrap()
            })
            .collect()
    };

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_rm".into(),
        name: "AccRm".into(),
        email: "rm@test.local".into(),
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

    let drive_id = "drv_rm";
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
        start_page_token: "tok_base".into(),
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
            id: "show_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "ShowA".into(),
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
            id: "f_strm".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "DelTarget.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 50,
            md5_checksum: "md5_strm".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "f_meta".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "del_meta.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "md5_meta".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "f_moved_meta".into(),
            drive_id: drive_id.into(),
            parent_id: "show_a".into(),
            name: "moved_old.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "md5_moved".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_rm".into();
    task.name = "TaskRm".into();
    task.download_missing_meta = false;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.protect_subtitles_on_delete = false;
    db.upsert_task(&task).await.unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_rm",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_next",
                    "changes": [
                        { "fileId": "f_strm", "removed": true },
                        { "fileId": "f_meta", "removed": true },
                        {
                            "fileId": "f_moved_meta",
                            "removed": false,
                            "file": {
                                "id": "f_moved_meta",
                                "name": "moved_new.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "128",
                                "md5Checksum": "md5_moved",
                                "modifiedTime": "2026-01-01T00:05:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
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

    let reports1 = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(reports1.len(), 1);
    assert_eq!(reports1[0].strm_deleted, 0);
    assert_eq!(reports1[0].meta_deleted_or_gc, 0);
    assert_eq!(reports1[0].errors.len(), 3);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_base",
        "token must stay at base_token when remove_file fails"
    );
    assert!(
        db.get_node("f_strm").await.unwrap().is_some(),
        "gd_nodes must retain deleted node while token is deferred to avoid split-brain"
    );
    assert_eq!(
        db.get_node("f_moved_meta").await.unwrap().unwrap().name,
        "moved_old.nfo",
        "gd_nodes must retain old name while token is deferred"
    );

    // Run a second time while fault persists to verify consecutive deferral warning is logged.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    let logs: Vec<String> = coord
        .log_ring
        .lock()
        .iter()
        .map(|ev| ev.message.clone())
        .collect();
    assert!(
        logs.iter().any(|m| m.contains("已连续暂缓 2 次")),
        "repeated deferrals on the same base_token must emit a consecutive deferral warning"
    );

    // Clear the local faults so the next retry can delete all three files cleanly.
    #[cfg(not(windows))]
    {
        std::fs::remove_dir(&blocked_strm).unwrap();
        std::fs::remove_dir(&blocked_meta).unwrap();
        std::fs::remove_dir(&blocked_moved_meta).unwrap();
        std::fs::write(&blocked_strm, b"/mnt/ShowA/DelTarget.mkv").unwrap();
        std::fs::write(&blocked_meta, b"<nfo/>").unwrap();
        std::fs::write(&blocked_moved_meta, b"<nfo/>").unwrap();
    }
    #[cfg(windows)]
    {
        win_locks.clear();
    }

    let reports3 = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(reports3.len(), 1);
    assert!(reports3[0].errors.is_empty());
    assert_eq!(reports3[0].strm_deleted, 1);
    assert_eq!(reports3[0].meta_deleted_or_gc, 2);
    assert!(!blocked_strm.exists());
    assert!(!blocked_meta.exists());
    assert!(!blocked_moved_meta.exists());
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_next",
        "token must advance once faults clear and retry succeeds"
    );
    assert!(db.get_node("f_strm").await.unwrap().is_none());
    assert!(db.get_node("f_meta").await.unwrap().is_none());
    assert_eq!(
        db.get_node("f_moved_meta").await.unwrap().unwrap().name,
        "moved_new.nfo"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_incremental_meta_transfer_errors_defer_token_and_non_retryable_warning_advances() {
    use axum::{
        routing::{get, patch, post},
        Json, Router,
    };
    use std::sync::atomic::AtomicBool;

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_meta_err_gate_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed local metadata file newer than cloud for upload test.
    let local_up_nfo = strm_dir.join("ShowA").join("upload_me.nfo");
    std::fs::write(&local_up_nfo, b"<movie>local-newer</movie>").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_meta_gate".into(),
        name: "AccMetaGate".into(),
        email: "mg@test.local".into(),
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

    let drive_id = "drv_meta_gate";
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
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let show_dir_node = CloudNode {
        id: "show_a".into(),
        drive_id: drive_id.into(),
        parent_id: drive_id.into(),
        name: "ShowA".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(&drive, &[show_dir_node])
        .await
        .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_mg".into();
    task.name = "TaskMg".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    task.upload_meta_whitelist = ".nfo".into();
    db.upsert_task(&task).await.unwrap();

    let fail_transfers = Arc::new(AtomicBool::new(true));
    let fail_dl = fail_transfers.clone();
    let fail_up = fail_transfers.clone();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_mg",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_2",
                    "changes": [
                        {
                            "fileId": "meta_dl_1",
                            "removed": false,
                            "file": {
                                "id": "meta_dl_1",
                                "name": "download_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_dl_1",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_up_1",
                            "removed": false,
                            "file": {
                                "id": "meta_up_1",
                                "name": "upload_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "10",
                                "md5Checksum": "different_cloud_md5",
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(move || {
                let fail = fail_dl.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "simulated download failure".to_string(),
                        )
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            "<movie>downloaded</movie>".to_string(),
                        )
                    }
                }
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            patch(move || {
                let fail = fail_up.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({ "error": "simulated upload failure" })),
                        )
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "id": "meta_up_1",
                                "name": "upload_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "26",
                                "md5Checksum": "md5_uploaded_ok",
                                "modifiedTime": "2026-01-01T00:05:00Z",
                                "trashed": false
                            })),
                        )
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

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // First attempt: both metadata download and metadata upload fail with HTTP 500.
    let rep_fail = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(rep_fail.len(), 1);
    assert!(
        rep_fail[0].errors.len() >= 2,
        "both download and upload failures must be recorded in stats.errors"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_1",
        "start_page_token must remain at tok_1 when metadata transfers fail"
    );
    assert!(
        db.get_node("meta_dl_1").await.unwrap().is_none(),
        "gd_nodes must remain at base_token while token advance is deferred"
    );

    // Clear fault: retry must succeed and advance token to tok_2.
    fail_transfers.store(false, Ordering::SeqCst);
    let rep_ok = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(rep_ok.len(), 1);
    assert!(rep_ok[0].errors.is_empty());
    assert_eq!(rep_ok[0].meta_downloaded, 1);
    assert_eq!(rep_ok[0].meta_uploaded, 1);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2"
    );
    assert!(strm_dir.join("ShowA").join("download_me.nfo").exists());

    // Non-retryable config warning (read-only account with upload enabled) must NOT block
    // token advancement on the next batch.
    let mut ro_acc = acc.clone();
    ro_acc.read_only_lock = true;
    db.upsert_account(&ro_acc).await.unwrap();
    let mut drv_reset = db.get_drive(drive_id).await.unwrap().unwrap();
    drv_reset.start_page_token = "tok_1".into();
    db.upsert_drive(&drv_reset).await.unwrap();

    let rep_ro = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep_ro.len(), 1);
    assert!(
        rep_ro[0]
            .errors
            .iter()
            .any(|e| e.contains("元数据回传跳过：")),
        "missing writable account warning should still be surfaced"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2",
        "non-retryable missing writable account warning must not wedge start_page_token"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_classify_non_retryable_apply_errors_http_and_os() {
    use crate::engine::helpers::is_non_retryable_apply_error;

    // Permanent Google Drive HTTP errors and reasons must not stall start_page_token.
    for permanent in [
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：Forbidden",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：fileNotDownloadable",
        "ShowA/poster.nfo: Google Drive API 返回错误 (HTTP 403)：insufficientFilePermissions",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 404)：File not found",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 410)：Gone",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 451)：Unavailable For Legal Reasons",
        "ShowA/poster.nfo: cannotDownloadAbusiveFile",
        "ShowA/poster.nfo: File name too long (os error 36)",
        "ShowA/poster.nfo: Invalid argument (os error 22)",
        "ShowA/poster.nfo: Read-only file system (os error 30)",
        "ShowA/poster.nfo: Permission denied (os error 13)",
        "ShowA/poster.nfo: Access is denied. (os error 5)",
        "ShowA/poster.nfo: No such file or directory (os error 2)",
        "ShowA/poster.nfo: The system cannot find the file specified. (os error 2)",
        "元数据回传跳过：无可用可写账号",
        "账号 'ro' 已开启只读保护，禁止上传元数据至 Google Drive",
    ] {
        assert!(
            is_non_retryable_apply_error(permanent),
            "expected permanent/non-retryable classification for: {}",
            permanent
        );
    }

    // Transient HTTP rate-limit/5xx and transient OS errors must remain retryable.
    for retryable in [
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：userRateLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：rateLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：dailyLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：downloadQuotaExceeded",
        "ShowA/poster.nfo: HTTP 429 Too Many Requests",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 500)：Internal Server Error",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 503)：Service Unavailable",
        "ShowA/poster.nfo: operation timed out",
        "删除本地 STRM 失败 ShowA/Ep.strm: Is a directory (os error 21)",
        "删除本地 STRM 失败 ShowA/Ep.strm: sharing violation (os error 32)",
    ] {
        assert!(
            !is_non_retryable_apply_error(retryable),
            "expected retryable classification for: {}",
            retryable
        );
    }
}

#[tokio::test]
async fn test_incremental_permanent_errors_advance_immediately_without_stalling_drive() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir = std::env::temp_dir().join(format!("sf_inc_perm_err_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_perm".into(),
        name: "AccPerm".into(),
        email: "perm@test.local".into(),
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

    let drive_id = "drv_perm";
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
        start_page_token: "tok_perm_1".into(),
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
        &[CloudNode {
            id: "show_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut api_task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    api_task.id = "task_perm_api".into();
    api_task.name = "TaskPermApi".into();
    api_task.download_missing_meta = true;
    api_task.meta_download_source = MetaDownloadSource::DriveApi;
    db.upsert_task(&api_task).await.unwrap();

    let mount_strm_dir = tmp_dir.join("strm_mount");
    std::fs::create_dir_all(mount_strm_dir.join("ShowA")).unwrap();
    let mut mount_task = make_test_meta_task(drive_id, &mount_strm_dir, &mount_dir);
    mount_task.id = "task_perm_mount".into();
    mount_task.name = "TaskPermMount".into();
    mount_task.download_missing_meta = true;
    mount_task.meta_download_source = MetaDownloadSource::LocalMount;
    db.upsert_task(&mount_task).await.unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_perm",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_perm_2",
                    "changes": [
                        {
                            "fileId": "meta_403",
                            "removed": false,
                            "file": {
                                "id": "meta_403",
                                "name": "forbidden.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_403",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_404",
                            "removed": false,
                            "file": {
                                "id": "meta_404",
                                "name": "missing.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_404",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(|AxumPath(id): AxumPath<String>| async move {
                if id == "meta_403" {
                    (
                        StatusCode::FORBIDDEN,
                        r#"{"error":{"code":403,"message":"Only files with binary content can be downloaded.","errors":[{"reason":"fileNotDownloadable"}]}}"#,
                    )
                } else {
                    (
                        StatusCode::NOT_FOUND,
                        r#"{"error":{"code":404,"message":"File not found"}}"#,
                    )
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

    let reports = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(reports.len(), 2);
    assert!(
        reports.iter().all(|r| !r.errors.is_empty()),
        "permanent HTTP 403/404 and missing local-mount errors must still be reported in stats.errors"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_perm_2",
        "permanent per-file errors must not stall start_page_token"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_incremental_deferral_cap_force_advances_and_suppresses_retry_notification_history_storm(
) {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_cap_storm_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let webhook_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let alist_hits = Arc::new(AtomicUsize::new(0));
    let wh_c = webhook_hits.clone();
    let rc_c = rclone_hits.clone();
    let al_c = alist_hits.clone();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_cap",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_cap_2",
                    "changes": [
                        {
                            "fileId": "vid_ok",
                            "removed": false,
                            "file": {
                                "id": "vid_ok",
                                "name": "Movie.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_a"],
                                "size": "104857600",
                                "md5Checksum": "md5_vid",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_500",
                            "removed": false,
                            "file": {
                                "id": "meta_500",
                                "name": "broken.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_500",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "persistent transient-looking 500",
                )
            }),
        )
        .route(
            "/webhook",
            post(move || {
                let c = wh_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let c = rc_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": { "": "OK" } }))
                }
            }),
        )
        .route(
            "/api/fs/list",
            post(move || {
                let c = al_c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "code": 200, "message": "success" }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 0;
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_1".into(),
        name: "TestWH".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        timeout_seconds: 5,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_1".into(),
        name: "TestRC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 5,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![PathRule {
            from_prefix: "/MediaDrive".into(),
            to_prefix: "MediaDrive".into(),
        }],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al_1".into(),
        name: "TestAL".into(),
        enabled: true,
        host: base_url.clone(),
        token: "tok".into(),
        timeout_seconds: 5,
        mappings: vec![],
        regex_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let acc = GoogleAccount {
        id: "acc_cap".into(),
        name: "AccCap".into(),
        email: "cap@test.local".into(),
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

    let drive_id = "drv_cap";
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
        start_page_token: "tok_cap_1".into(),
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
        &[CloudNode {
            id: "show_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_cap".into();
    task.name = "TaskCap".into();
    task.download_missing_meta = true;
    task.force_overwrite_strm = true;
    db.upsert_task(&task).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Initial deferred attempt: records 1 history entry and dispatches downstream once.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_cap_1"
    );
    let hist_after_1 = db.list_history(50).await.unwrap().len();
    assert_eq!(hist_after_1, 1);
    let wh_after_1 = webhook_hits.load(Ordering::SeqCst);
    let rc_after_1 = rclone_hits.load(Ordering::SeqCst);
    let al_after_1 = alist_hits.load(Ordering::SeqCst);
    assert!(wh_after_1 >= 1, "initial attempt should notify webhook");
    assert!(rc_after_1 >= 1, "initial attempt should notify rclone");
    assert!(al_after_1 >= 1, "initial attempt should notify alist");

    // Consecutive deferred retries (attempts 2 and 3) must keep token deferred while
    // suppressing duplicate history rows and downstream/Rclone/Alist notifications.
    for attempt in 2..=crate::engine::MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let _ = coord
            .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
            .await
            .unwrap();
        assert_eq!(
            db.get_drive(drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_cap_1",
            "attempt {} should still defer before cap is exceeded",
            attempt
        );
        assert_eq!(
            db.list_history(50).await.unwrap().len(),
            hist_after_1,
            "attempt {} must suppress duplicate history rows",
            attempt
        );
        assert_eq!(
            webhook_hits.load(Ordering::SeqCst),
            wh_after_1,
            "attempt {} must suppress duplicate webhook calls",
            attempt
        );
        assert_eq!(
            rclone_hits.load(Ordering::SeqCst),
            rc_after_1,
            "attempt {} must suppress duplicate rclone refreshes",
            attempt
        );
        assert_eq!(
            alist_hits.load(Ordering::SeqCst),
            al_after_1,
            "attempt {} must suppress duplicate alist refreshes",
            attempt
        );
    }

    // Next attempt exceeds MAX_CONSECUTIVE_TOKEN_DEFERRALS: logs ERROR and force-advances.
    let _ = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_cap_2",
        "reaching consecutive deferral cap must force-advance start_page_token"
    );
    assert!(
        db.get_node("vid_ok").await.unwrap().is_some(),
        "force-commit on deferral cap must commit gd_nodes along with new_token"
    );
    assert_eq!(
        rclone_hits.load(Ordering::SeqCst),
        rc_after_1,
        "force-advance on deferral cap must not re-fire duplicate rclone refreshes"
    );
    assert_eq!(
        alist_hits.load(Ordering::SeqCst),
        al_after_1,
        "force-advance on deferral cap must not re-fire duplicate alist refreshes"
    );
    let has_cap_error_log = coord
        .log_ring
        .lock()
        .iter()
        .any(|ev| ev.level == "ERROR" && ev.message.contains("达到暂缓上限"));
    assert!(
        has_cap_error_log,
        "force-advance on deferral cap must emit an ERROR log"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

fn make_cb_test_drive(drive_id: &str, account_id: &str, drive_name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    }
}

#[tokio::test]
async fn test_circuit_breaker_ignores_unchanged_invalid_and_duplicate_create_candidates() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("cb_prevalidate.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    for i in 1..=5 {
        std::fs::write(
            show_dir.join(format!("Del{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Del{:02}.mkv", i),
        )
        .unwrap();
    }
    for i in 1..=2 {
        std::fs::write(
            show_dir.join(format!("Existing{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Existing{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_pv", "proj-pv", true);
    let drive = make_cb_test_drive("drv_pv", &acc.id, "MediaDrive");
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_pv".into();
    task.cloud_monitor_path = "/MediaDrive".into();
    task.strm_mode = StrmMode::Local;
    task.local_mount_root = "/mnt".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 3;
    task.max_delete_ratio = 0.99;

    let mk_add = |id: &str, path: &str, name: &str| ResolvedCloudChange {
        file_id: id.into(),
        is_dir: false,
        old_path: None,
        new_path: Some(path.into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: id.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "md5".into(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };

    let mut batch: Vec<ResolvedCloudChange> = (1..=5)
        .map(|i| ResolvedCloudChange {
            file_id: format!("del_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Del{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Del{:02}.mkv", i),
            old_parent_id: "p_show".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();
    // Two unchanged existing targets, two invalid path-traversal targets, and two duplicates of one new target
    batch.push(mk_add(
        "ex_1",
        "/MediaDrive/ShowA/Existing01.mkv",
        "Existing01.mkv",
    ));
    batch.push(mk_add(
        "ex_2",
        "/MediaDrive/ShowA/Existing02.mkv",
        "Existing02.mkv",
    ));
    batch.push(mk_add("bad_1", "/MediaDrive/../escape1.mkv", "escape1.mkv"));
    batch.push(mk_add("bad_2", "/MediaDrive/../escape2.mkv", "escape2.mkv"));
    batch.push(mk_add(
        "dup_1",
        "/MediaDrive/ShowA/NewUnique.mkv",
        "NewUnique.mkv",
    ));
    batch.push(mk_add(
        "dup_2",
        "/MediaDrive/ShowA/NewUnique.mkv",
        "NewUnique.mkv",
    ));

    let overlay = StagedTreeOverlay::default();
    let (blocked_stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &batch, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(
        blocked_stats.circuit_breaker_triggered,
        "5 deletes minus 1 verified new create (= 4) must exceed max_delete_count 3"
    );
    assert_eq!(blocked_stats.strm_deleted, 0);
    assert_eq!(blocked_stats.strm_created, 1);
    assert!(show_dir.join("Del01.strm").exists());
    assert!(show_dir.join("NewUnique.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 0);

    // Raise threshold so deletes proceed; actual_net_deletes must subtract only stats.strm_created
    task.max_delete_count = 10;
    let (applied_stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &batch, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(!applied_stats.circuit_breaker_triggered);
    assert_eq!(applied_stats.strm_deleted, 5);
    assert_eq!(applied_stats.strm_created, 0);
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        5,
        "unchanged, invalid, and duplicate candidates must not reduce actual_net_deletes"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_circuit_breaker_delete_ledger_persists_across_coordinator_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("cb_restart.db");
    let db1 = Database::open(&db_path).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db1.save_config(&cfg).await.unwrap();
    let coord1 = SyncCoordinator::new(
        db1,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    for i in 1..=20 {
        std::fs::write(
            show_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/MediaDrive/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_rst", "proj-rst", true);
    let drive = make_cb_test_drive("drv_rst", &acc.id, "MediaDrive");
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_rst".into();
    task.cloud_monitor_path = "/MediaDrive".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 15;
    task.max_delete_ratio = 0.99;

    let mk_del = |i: usize| ResolvedCloudChange {
        file_id: format!("ep_{}", i),
        is_dir: false,
        old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
        new_path: None,
        old_name: format!("Ep{:02}.mkv", i),
        old_parent_id: "p_show".into(),
        old_md5: String::new(),
        old_size: 0,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let overlay = StagedTreeOverlay::default();
    let batch1: Vec<ResolvedCloudChange> = (1..=10).map(mk_del).collect();
    let (stats1, _) = coord1
        .apply_changes_to_task(&task, &acc, &drive, &batch1, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(!stats1.circuit_breaker_triggered);
    assert_eq!(stats1.strm_deleted, 10);
    coord1.shutdown_log_writer().await;

    // Simulate process restart with a fresh Database handle and SyncCoordinator
    let db2 = Database::open(&db_path).unwrap();
    let coord2 = SyncCoordinator::new(
        db2,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let batch2: Vec<ResolvedCloudChange> = (11..=16).map(mk_del).collect();
    let (stats2, _) = coord2
        .apply_changes_to_task(&task, &acc, &drive, &batch2, &overlay, &cfg, "inc", false)
        .await
        .unwrap();
    assert!(
        stats2.circuit_breaker_triggered,
        "persisted 10 deletes + 6 new deletes (= 16) must trigger breaker after restart"
    );
    assert_eq!(stats2.strm_deleted, 0);
    assert!(show_dir.join("Ep11.strm").exists());
    assert!(show_dir.join("Ep16.strm").exists());
    assert_eq!(coord2.recent_task_delete_count(&task.id).await.unwrap(), 10);

    coord2.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cas_mismatch_retries_without_deleting_local_strms_or_recording_ledger() {
    use axum::{
        extract::{Query, State},
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone)]
    struct CasState {
        db: Database,
        drive_id: String,
        target_strm: PathBuf,
        changes_hits: Arc<AtomicUsize>,
        strm_existed_on_retry: Arc<AtomicBool>,
        ledger_on_retry: Arc<AtomicUsize>,
    }

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cas_retry.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let target_strm = show_dir.join("Ep01.strm");
    std::fs::write(&target_strm, "/mnt/CasDrive/ShowA/Ep01.mkv").unwrap();

    let state = CasState {
        db: db.clone(),
        drive_id: "drv_cas_del".into(),
        target_strm: target_strm.clone(),
        changes_hits: Arc::new(AtomicUsize::new(0)),
        strm_existed_on_retry: Arc::new(AtomicBool::new(false)),
        ledger_on_retry: Arc::new(AtomicUsize::new(usize::MAX)),
    };

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cas", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(
                |State(st): State<CasState>,
                 Query(params): Query<std::collections::HashMap<String, String>>| async move {
                    let hit = st.changes_hits.fetch_add(1, Ordering::SeqCst);
                    if hit == 0 {
                        assert_eq!(params.get("pageToken").map(String::as_str), Some("tok_1"));
                        Json(json!({
                            "newStartPageToken": "tok_2",
                            "changes": [
                                { "fileId": "f_ep01", "removed": true },
                                {
                                    "fileId": "f_meta_hook",
                                    "removed": false,
                                    "file": {
                                        "id": "f_meta_hook",
                                        "name": "hook.nfo",
                                        "mimeType": "text/xml",
                                        "parents": ["dir_show"],
                                        "size": "8",
                                        "md5Checksum": "md5_hook",
                                        "modifiedTime": "2026-01-02T00:00:00Z",
                                        "trashed": false
                                    }
                                }
                            ]
                        }))
                    } else {
                        assert_eq!(
                            params.get("pageToken").map(String::as_str),
                            Some("tok_concurrent")
                        );
                        st.strm_existed_on_retry
                            .store(st.target_strm.exists(), Ordering::SeqCst);
                        let ledger = st
                            .db
                            .sum_recent_task_deletes_at(
                                "task_cas_del",
                                Utc::now().timestamp(),
                                15 * 60,
                            )
                            .await
                            .unwrap();
                        st.ledger_on_retry.store(ledger, Ordering::SeqCst);
                        Json(json!({
                            "newStartPageToken": "tok_concurrent",
                            "changes": []
                        }))
                    }
                },
            ),
        )
        .route(
            "/drive/v3/files/f_meta_hook",
            get(|State(st): State<CasState>| async move {
                // Simulate a concurrent cursor advance right before CAS commit
                let mut drv = st.db.get_drive(&st.drive_id).await.unwrap().unwrap();
                drv.start_page_token = "tok_concurrent".into();
                st.db.upsert_drive(&drv).await.unwrap();
                "<hook/>"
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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cas_del", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_cb_test_drive("drv_cas_del", &acc.id, "CasDrive");
    drive.start_page_token = "tok_1".into();
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_show".into(),
                drive_id: "drv_cas_del".into(),
                parent_id: "drv_cas_del".into(),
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
                id: "f_ep01".into(),
                drive_id: "drv_cas_del".into(),
                parent_id: "dir_show".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_ep01".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_cas_del", &strm_dir, &mount_dir);
    task.id = "task_cas_del".into();
    task.cloud_monitor_path = "/CasDrive".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let reports = coord
        .run_drive_incremental_sync("drv_cas_del", "ManualIncremental", false)
        .await
        .unwrap();
    assert!(reports.is_empty());
    assert_eq!(state.changes_hits.load(Ordering::SeqCst), 2);
    assert!(
        state.strm_existed_on_retry.load(Ordering::SeqCst),
        "CAS mismatch retry must not delete local STRM files before commit succeeds"
    );
    assert_eq!(
        state.ledger_on_retry.load(Ordering::SeqCst),
        0,
        "CAS mismatch retry must not write to task_delete_events before commit succeeds"
    );
    assert!(target_strm.exists());
    assert!(
        !show_dir.join("hook.nfo").exists(),
        "CAS mismatch retry must not move staged metadata into final target path before commit"
    );
    assert_eq!(
        coord
            .recent_task_delete_count("task_cas_del")
            .await
            .unwrap(),
        0
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_same_path_meta_and_folder_replace_survive_post_commit_deletes() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("same_path_meta_replace.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_a = strm_dir.join("ShowA");
    let show_b = strm_dir.join("ShowB");
    std::fs::create_dir_all(&show_a).unwrap();
    std::fs::create_dir_all(&show_b).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed old metadata files that will be deleted and replaced at the exact same paths.
    std::fs::write(show_a.join("poster.nfo"), "<old-poster/>").unwrap();
    std::fs::write(show_b.join("tvshow.nfo"), "<old-tvshow/>").unwrap();
    std::fs::write(show_b.join("Ep01.strm"), "/mnt/ReplaceDrive/ShowB/Ep01.mp4").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_rep", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/f_poster_new",
            get(|| async { "<new-poster/>" }),
        )
        .route(
            "/drive/v3/files/f_tvshow_new",
            get(|| async { "<new-tvshow/>" }),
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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_rep", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let drive = make_cb_test_drive("drv_rep", &acc.id, "ReplaceDrive");
    db.upsert_drive(&drive).await.unwrap();

    // KeepLocal would skip downloading if stale pre-delete disk state were inspected.
    let mut task = make_test_meta_task("drv_rep", &strm_dir, &mount_dir);
    task.id = "task_rep".into();
    task.cloud_monitor_path = "/ReplaceDrive".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let new_poster_node = CloudNode {
        id: "f_poster_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_a".into(),
        name: "poster.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 13,
        md5_checksum: "md5_poster_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let new_tvshow_node = CloudNode {
        id: "f_tvshow_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_b_new".into(),
        name: "tvshow.nfo".into(),
        mime_type: "text/xml".into(),
        is_dir: false,
        size: 13,
        md5_checksum: "md5_tvshow_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let new_ep01_node = CloudNode {
        id: "f_ep01_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: "dir_b_new".into(),
        name: "Ep01.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024 * 1024 * 50,
        md5_checksum: "md5_ep01_new".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut overlay = StagedTreeOverlay::default();
    overlay.upsert(CloudNode {
        id: "dir_b_new".into(),
        drive_id: drive.drive_id.clone(),
        parent_id: drive.drive_id.clone(),
        name: "ShowB".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    });
    overlay.upsert(new_tvshow_node);
    overlay.upsert(new_ep01_node);

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_poster_old".into(),
            is_dir: false,
            old_path: Some("/ReplaceDrive/ShowA/poster.nfo".into()),
            new_path: None,
            old_parent_id: "dir_a".into(),
            old_name: "poster.nfo".into(),
            old_md5: "md5_poster_old".into(),
            old_size: 13,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_poster_new".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/ReplaceDrive/ShowA/poster.nfo".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(new_poster_node),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "dir_b_old".into(),
            is_dir: true,
            old_path: Some("/ReplaceDrive/ShowB".into()),
            new_path: None,
            old_parent_id: "old_parent_b".into(),
            old_name: "ShowB".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 2,
        },
        ResolvedCloudChange {
            file_id: "dir_b_new".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/ReplaceDrive/ShowB".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];

    let cfg = AppConfig::default();
    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();

    assert!(
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert_eq!(stats.meta_downloaded, 2);
    assert_eq!(
        std::fs::read_to_string(show_a.join("poster.nfo")).unwrap(),
        "<new-poster/>"
    );
    assert_eq!(
        std::fs::read_to_string(show_b.join("tvshow.nfo")).unwrap(),
        "<new-tvshow/>"
    );
    assert!(std::fs::read_to_string(show_b.join("Ep01.strm"))
        .unwrap()
        .contains("Ep01.mkv"));
    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(".strmflow_stage_")
    });
    assert!(!leftover_stage, "staging directory must be cleaned up");

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_extension_wash_with_paired_orphan_gc_preserves_updated_nfo() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("wash_gc_nfo.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_a = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    std::fs::write(show_a.join("Ep01.strm"), "/mnt/GcDrive/ShowA/Ep01.mp4").unwrap();
    std::fs::write(show_a.join("Ep01.nfo"), "<old-ep01/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_gc", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/f_ep01_nfo",
            get(|| async { "<updated-ep01-nfo/>" }),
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
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_gc", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let drive = make_cb_test_drive("drv_gc", &acc.id, "GcDrive");
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task("drv_gc", &strm_dir, &mount_dir);
    task.id = "task_gc".into();
    task.cloud_monitor_path = "/GcDrive".into();
    task.strm_exts = ".mp4,.mkv".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;
    task.enable_paired_orphan_gc = true;
    task.protect_subtitles_on_delete = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let overlay = StagedTreeOverlay::default();
    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_ep01".into(),
            is_dir: false,
            old_path: Some("/GcDrive/ShowA/Ep01.mp4".into()),
            new_path: Some("/GcDrive/ShowA/Ep01.mkv".into()),
            old_parent_id: "dir_a".into(),
            old_name: "Ep01.mp4".into(),
            old_md5: "md5_mp4".into(),
            old_size: 1024 * 1024 * 40,
            new_node: Some(CloudNode {
                id: "f_ep01".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir_a".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_mkv".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_ep01_nfo".into(),
            is_dir: false,
            old_path: Some("/GcDrive/ShowA/Ep01.nfo".into()),
            new_path: Some("/GcDrive/ShowA/Ep01.nfo".into()),
            old_parent_id: "dir_a".into(),
            old_name: "Ep01.nfo".into(),
            old_md5: "md5_old_nfo".into(),
            old_size: 11,
            new_node: Some(CloudNode {
                id: "f_ep01_nfo".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "dir_a".into(),
                name: "Ep01.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 19,
                md5_checksum: "md5_new_nfo".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        },
    ];

    let cfg = AppConfig::default();
    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();

    assert!(
        stats.errors.is_empty(),
        "unexpected errors: {:?}",
        stats.errors
    );
    assert!(!stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 1);
    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.meta_downloaded, 1);
    assert!(std::fs::read_to_string(show_a.join("Ep01.strm"))
        .unwrap()
        .contains("Ep01.mkv"));
    assert_eq!(
        std::fs::read_to_string(show_a.join("Ep01.nfo")).unwrap(),
        "<updated-ep01-nfo/>",
        "paired orphan GC must not wipe freshly downloaded Ep01.nfo"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_circuit_breaker_batch_extension_wash_same_path_strm_zero_net_deletes() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("cb_batch_wash.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let mut changes = Vec::with_capacity(20);
    for i in 1..=20 {
        let ep = format!("Ep{:02}", i);
        std::fs::write(
            show_dir.join(format!("{}.strm", ep)),
            format!("/mnt/WashDrive/ShowA/{}.mp4", ep),
        )
        .unwrap();
        changes.push(ResolvedCloudChange {
            file_id: format!("f_ep_{:02}", i),
            is_dir: false,
            old_path: Some(format!("/WashDrive/ShowA/{}.mp4", ep)),
            new_path: Some(format!("/WashDrive/ShowA/{}.mkv", ep)),
            old_parent_id: "dir_show".into(),
            old_name: format!("{}.mp4", ep),
            old_md5: format!("md5_mp4_{:02}", i),
            old_size: 1024 * 1024 * 40,
            new_node: Some(CloudNode {
                id: format!("f_ep_{:02}", i),
                drive_id: "drv_wash".into(),
                parent_id: "dir_show".into(),
                name: format!("{}.mkv", ep),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 60,
                md5_checksum: format!("md5_mkv_{:02}", i),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        });
    }

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = make_test_sa_account("acc_wash", "proj-wash", true);
    let drive = make_cb_test_drive("drv_wash", &acc.id, "WashDrive");
    let mut task = make_test_meta_task("drv_wash", &strm_dir, &mount_dir);
    task.id = "task_wash".into();
    task.cloud_monitor_path = "/WashDrive".into();
    task.strm_exts = ".mp4,.mkv".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 5;
    task.max_delete_ratio = 0.2;
    task.enable_paired_orphan_gc = false;

    let overlay = StagedTreeOverlay::default();
    let cfg = AppConfig::default();
    let (stats, _) = coord
        .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
        .await
        .unwrap();

    assert!(
        !stats.circuit_breaker_triggered,
        "batch extension wash of 20 same-path STRMs must have 0 net deletes and not trip circuit breaker"
    );
    assert_eq!(stats.strm_deleted, 20);
    assert_eq!(stats.strm_created, 20);
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        0,
        "zero net deletes must record 0 in delete ledger"
    );
    for i in 1..=20 {
        let ep_strm = show_dir.join(format!("Ep{:02}.strm", i));
        assert!(ep_strm.exists());
        assert!(std::fs::read_to_string(&ep_strm)
            .unwrap()
            .contains(&format!("Ep{:02}.mkv", i)));
    }

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_post_commit_cancellation_completes_committed_task_apply() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelPostCommitState {
        coord: SyncCoordinator,
        strm_dir: PathBuf,
        held_guard: Arc<parking_lot::Mutex<Option<crate::engine::locks::StrmDirLockGuard>>>,
    }

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_post_commit_cancel.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let doomed_strm = show_dir.join("OldEp.strm");
    std::fs::write(&doomed_strm, "/mnt/PostCancelDrive/ShowA/OldEp.mkv").unwrap();

    let held_guard = Arc::new(parking_lot::Mutex::new(None));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let st = CancelPostCommitState {
        coord: coord.clone(),
        strm_dir: strm_dir.clone(),
        held_guard: Arc::clone(&held_guard),
    };

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_pc", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_2",
                    "changes": [
                        { "fileId": "f_old_ep", "removed": true },
                        {
                            "fileId": "f_meta_hook",
                            "removed": false,
                            "file": {
                                "id": "f_meta_hook",
                                "name": "hook.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_show"],
                                "size": "7",
                                "md5Checksum": "md5_hook",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/f_meta_hook",
            get(|State(st): State<CancelPostCommitState>| async move {
                // Acquire strm_dir_locks during pre-commit download (when task released it)
                // so post-commit apply must wait on contended strm_dir_locks after CAS commit.
                let guard = st
                    .coord
                    .try_lock_strm_dir(&st.strm_dir)
                    .expect("strm_dir_locks must be free during pre-commit metadata download");
                *st.held_guard.lock() = Some(guard);
                "<hook/>"
            }),
        )
        .with_state(st);

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let acc = make_test_sa_account_with_token_uri("acc_pc", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_cb_test_drive("drv_pc", &acc.id, "PostCancelDrive");
    drive.start_page_token = "tok_1".into();
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_show".into(),
                drive_id: "drv_pc".into(),
                parent_id: "drv_pc".into(),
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
                id: "f_old_ep".into(),
                drive_id: "drv_pc".into(),
                parent_id: "dir_show".into(),
                name: "OldEp.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_old_ep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_pc", &strm_dir, &mount_dir);
    task.id = "task_pc".into();
    task.cloud_monitor_path = "/PostCancelDrive".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 10;
    task.max_delete_ratio = 0.99;
    db.upsert_task(&task).await.unwrap();

    let ctrl = Arc::new(JobControl::new());
    let entered_apply_notify = Arc::new(tokio::sync::Notify::new());
    coord.set_test_post_token_check_notify(Arc::clone(&entered_apply_notify));
    let coord_bg = coord.clone();
    let ctrl_bg = Arc::clone(&ctrl);
    let handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync_with_control(
                "drv_pc",
                "ManualIncremental",
                false,
                Some(&ctrl_bg),
            )
            .await
    });

    // Wait deterministically until pre-apply token check has passed and the sync has entered
    // the non-cancellable local apply phase (where it blocks on our held strm_dir_locks guard).
    tokio::time::timeout(Duration::from_secs(5), entered_apply_notify.notified())
        .await
        .expect("sync must reach post-token-check local apply phase");
    assert!(
        held_guard.lock().is_some(),
        "metadata download handler must have acquired held_guard before local apply"
    );
    assert_eq!(
        db.get_drive("drv_pc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_1",
        "start_page_token must remain at base_token while local apply is blocked on strm_dir_locks"
    );

    // Trigger cancellation while local apply is queued on strm_dir_locks, then release the lock.
    ctrl.cancel();
    tokio::task::yield_now().await;
    drop(held_guard.lock().take());

    let reports = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("local apply and atomic CAS commit must complete after lock release")
        .unwrap()
        .expect("in-flight local apply and CAS commit must not abort on cancellation");

    assert_eq!(
        db.get_drive("drv_pc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2",
        "CAS commit must advance start_page_token to tok_2 after local apply completes"
    );

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].strm_deleted, 1);
    assert_eq!(reports[0].meta_downloaded, 1);
    assert!(
        !doomed_strm.exists(),
        "committed local delete must complete"
    );
    assert_eq!(
        std::fs::read_to_string(show_dir.join("hook.nfo")).unwrap(),
        "<hook/>",
        "committed staged metadata must be moved into place"
    );
    assert_eq!(
        coord.recent_task_delete_count("task_pc").await.unwrap(),
        1,
        "committed delete ledger update must be recorded"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reconcile_drive_after_cloud_mutation_typed_outcomes() {
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::AtomicU8;

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("reconcile_outcomes.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_rec".into(),
        name: "RecAcc".into(),
        email: "rec@example.com".into(),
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

    let mut drive = DriveRecord {
        drive_id: "drv_rec".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RecDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    // Mode 0: empty changes, Mode 1: CAS conflict on every call, Mode 2: committed change.
    let mode = Arc::new(AtomicU8::new(0));
    let cas_seq = Arc::new(AtomicUsize::new(0));
    let mode_c = Arc::clone(&mode);
    let cas_seq_c = Arc::clone(&cas_seq);
    let db_c = db.clone();

    let app = Router::new().route(
        "/drive/v3/changes",
        get(move || {
            let mode = Arc::clone(&mode_c);
            let cas_seq = Arc::clone(&cas_seq_c);
            let db = db_c.clone();
            async move {
                match mode.load(Ordering::SeqCst) {
                    0 => Json(serde_json::json!({
                        "newStartPageToken": "tok_1",
                        "changes": []
                    })),
                    1 => {
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_rec", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_rec"],
                                    "size": "1024",
                                    "md5Checksum": "md5_cas",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]
                        }))
                    }
                    _ => Json(serde_json::json!({
                        "newStartPageToken": "tok_committed",
                        "changes": [{
                            "fileId": "f_ok",
                            "removed": false,
                            "file": {
                                "id": "f_ok",
                                "name": "Committed.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["drv_rec"],
                                "size": "2048",
                                "md5Checksum": "md5_ok",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }]
                    })),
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
    gdrive.seed_test_access_token(&acc.id, "tok_rec");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Untokenized and missing drive paths.
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_missing", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );

    // Tokenize the drive.
    drive.start_page_token = "tok_1".into();
    db.upsert_drive(&drive).await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 0)
            .await
            .unwrap(),
        ReconcileOutcome::Committed
    );

    // Empty Changes API response on a tokenized drive returns FallbackRequired without allowing
    // callers to fabricate gd_nodes writes.
    mode.store(0, Ordering::SeqCst);
    let empty_outcome = coord
        .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
        .await
        .unwrap();
    assert_eq!(empty_outcome, ReconcileOutcome::FallbackRequired);
    assert!(!empty_outcome.should_write_sqlite_fallback());
    assert!(!ReconcileOutcome::Committed.should_write_sqlite_fallback());
    assert!(!ReconcileOutcome::Deferred.should_write_sqlite_fallback());
    assert!(ReconcileOutcome::Untokenized.should_write_sqlite_fallback());

    // CAS retry exhaustion requires fallback.
    mode.store(1, Ordering::SeqCst);
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::FallbackRequired
    );
    assert!(cas_seq.load(Ordering::SeqCst) >= 3);

    // Mount health abort requires fallback.
    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_bad".into(),
        name: "BrokenMount".into(),
        enabled: true,
        sign_file: tmp_dir
            .path()
            .join("missing_mount_dir")
            .join(".sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();
    let bad_task = SyncTask {
        id: "task_bad_mount".into(),
        name: "BadMountTask".into(),
        enabled: true,
        drive_id: "drv_rec".into(),
        cloud_monitor_path: "/RecDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: tmp_dir.path().join("strm").to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: "mg_bad".into(),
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
    db.upsert_task(&bad_task).await.unwrap();
    mode.store(2, Ordering::SeqCst);
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::FallbackRequired
    );
    assert!(db.get_node("f_ok").await.unwrap().is_none());

    // Remove the broken task and verify committed incremental catchup returns Committed.
    db.delete_task("task_bad_mount").await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Committed
    );
    assert!(db.get_node("f_ok").await.unwrap().is_some());
    assert_eq!(
        db.get_drive("drv_rec")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_committed"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reconcile_bulk_shared_drive_runs_healthy_task_and_aggregates_failure() {
    use axum::{routing::get, Json, Router};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let strm_bad = tmp_dir.path().join("strm_bad");
    let strm_ok = tmp_dir.path().join("strm_ok");
    std::fs::create_dir_all(&strm_bad).unwrap();
    std::fs::create_dir_all(&strm_ok).unwrap();

    let db = Database::open(&tmp_dir.path().join("bulk_shared.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_bulk".into(),
        name: "BulkAcc".into(),
        email: "bulk@example.com".into(),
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
        drive_id: "drv_bulk".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BulkDrive".into(),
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

    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_unhealthy".into(),
        name: "UnhealthyMount".into(),
        enabled: true,
        sign_file: tmp_dir
            .path()
            .join("nonexistent_mount")
            .join(".alive")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let make_task =
        |id: &str, name: &str, path: &str, out_dir: &std::path::Path, mg: &str| SyncTask {
            id: id.into(),
            name: name.into(),
            enabled: true,
            drive_id: "drv_bulk".into(),
            cloud_monitor_path: path.into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt".into(),
            strm_output_dir: out_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: mg.into(),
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
    db.upsert_task(&make_task(
        "task_1_bad",
        "TaskOneBad",
        "/BulkDrive/ShowA",
        &strm_bad,
        "mg_unhealthy",
    ))
    .await
    .unwrap();
    db.upsert_task(&make_task(
        "task_2_ok",
        "TaskTwoOk",
        "/BulkDrive/ShowB",
        &strm_ok,
        "",
    ))
    .await
    .unwrap();

    let app = Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_500" })) }),
        )
        .route(
            "/drive/v3/files",
            get(|| async {
                Json(serde_json::json!({
                    "files": [
                        {
                            "id": "dir_b",
                            "name": "ShowB",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_bulk"],
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        },
                        {
                            "id": "ep_b",
                            "name": "Ep01.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["dir_b"],
                            "size": "10485760",
                            "md5Checksum": "md5_b",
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
                    "newStartPageToken": "tok_500",
                    "changes": []
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_bulk");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let err = coord
        .reconcile_drive_after_cloud_mutation("drv_bulk", "FileManagerDelete", 500)
        .await
        .expect_err("bulk Shared Drive reconcile must report aggregated failure when task 1 fails");
    assert!(
        err.to_string().contains("TaskOneBad"),
        "aggregated error should name failing task 1, got: {}",
        err
    );
    assert!(
        strm_ok.join("Ep01.strm").exists(),
        "healthy task 2 must still execute when task 1 fails"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_incremental_sync_oversized_meta_queueing_and_bypass_modes() {
    use axum::{
        extract::{Path as AxumPath, State as AxumState},
        http::StatusCode,
        routing::get,
        Router,
    };

    let requested_files = Arc::new(Mutex::new(Vec::<String>::new()));
    let requested_srv = requested_files.clone();
    let app = Router::new()
        .route(
            "/drive/v3/files/:file_id",
            get(
                move |AxumState(reqs): AxumState<Arc<Mutex<Vec<String>>>>,
                      AxumPath(file_id): AxumPath<String>| async move {
                    reqs.lock().push(file_id.clone());
                    (StatusCode::OK, format!("<meta>{}</meta>", file_id))
                },
            ),
        )
        .with_state(requested_srv);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mnt");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let db = Database::open(&tmp.path().join("inc_oversized.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    let acc = make_test_sa_account("sa_inc_over", "proj_over", true);
    hub.seed_test_access_token(&acc.id, "tok_inc_over");
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_over".into(),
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
    };
    db.upsert_drive(&drive).await.unwrap();

    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.id = "task_inc_over".into();
    task.meta_download_source = MetaDownloadSource::DriveApi;
    task.meta_exts = ".nfo,.mka".into();
    task.max_meta_size_mb = 10;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let make_meta_change = |file_id: &str, name: &str, size: i64| ResolvedCloudChange {
        file_id: file_id.into(),
        is_dir: false,
        old_path: None,
        new_path: Some(format!("/MediaDrive/ShowA/{}", name)),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: file_id.into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "dir_show".into(),
            name: name.into(),
            mime_type: "application/octet-stream".into(),
            is_dir: false,
            size,
            md5_checksum: format!("md5_{}", file_id),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };

    // Approval enabled: normal metadata downloads while oversized metadata queues a pending batch.
    let initial_changes = vec![
        make_meta_change("f_small", "small.nfo", 128),
        make_meta_change("f_big_queue", "big_queue.mka", 20 * 1024 * 1024),
    ];
    let (stats_queued, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &initial_changes,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(stats_queued.meta_downloaded, 1);
    assert_eq!(stats_queued.meta_oversize_skipped, 1);
    let batch_id = stats_queued
        .pending_approval_id
        .clone()
        .expect("oversized metadata should enqueue a pending approval batch");
    assert!(strm_dir.join("ShowA/small.nfo").exists());
    assert!(!strm_dir.join("ShowA/big_queue.mka").exists());

    let queued_batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("queued OversizedMeta batch must be persisted");
    assert_eq!(queued_batch.kind, ApprovalBatchKind::OversizedMeta);
    assert_eq!(queued_batch.oversized_meta_items.len(), 1);
    assert_eq!(queued_batch.oversized_meta_items[0].file_id, "f_big_queue");
    assert_eq!(queued_batch.oversized_meta_items[0].limit_mb, 10);
    assert!(!queued_batch.oversized_meta_items[0].use_local_mount);
    let _ = db.take_pending_approval(&batch_id).await.unwrap();

    // Approval disabled: oversized metadata is skipped without creating any pending approval batch.
    task.oversized_meta_approval_enabled = false;
    db.upsert_task(&task).await.unwrap();
    let disabled_changes = vec![make_meta_change(
        "f_big_disabled",
        "big_disabled.mka",
        25 * 1024 * 1024,
    )];
    let (stats_disabled, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &disabled_changes,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(stats_disabled.meta_downloaded, 0);
    assert_eq!(stats_disabled.meta_oversize_skipped, 1);
    assert!(stats_disabled.pending_approval_id.is_none());
    assert!(!strm_dir.join("ShowA/big_disabled.mka").exists());
    assert!(db.list_pending_approvals().await.unwrap().is_empty());

    // max_meta_size_mb == 0 disables the size cap and downloads large metadata directly.
    task.max_meta_size_mb = 0;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();
    let unlimited_changes = vec![make_meta_change(
        "f_big_unlimited",
        "big_unlimited.mka",
        30 * 1024 * 1024,
    )];
    let (stats_unlimited, _) = coord
        .apply_changes_to_task(
            &task,
            &acc,
            &drive,
            &unlimited_changes,
            &overlay,
            &cfg,
            "inc",
            false,
        )
        .await
        .unwrap();
    assert_eq!(stats_unlimited.meta_downloaded, 1);
    assert_eq!(stats_unlimited.meta_oversize_skipped, 0);
    assert!(stats_unlimited.pending_approval_id.is_none());
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("ShowA/big_unlimited.mka")).unwrap(),
        "<meta>f_big_unlimited</meta>"
    );
    assert!(db.list_pending_approvals().await.unwrap().is_empty());
    assert_eq!(
        *requested_files.lock(),
        vec!["f_small".to_string(), "f_big_unlimited".to_string()]
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_sync_releases_strm_dir_lock_for_download_and_upload_and_commits_cas() {
    use axum::{
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct IncBothState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
        up_entered_tx: tokio::sync::watch::Sender<bool>,
        up_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let (up_entered_tx, mut up_entered_rx) = tokio::sync::watch::channel(false);
    let (up_release_tx, up_release_rx) = tokio::sync::watch::channel(false);

    let mock_state = IncBothState {
        dl_entered_tx,
        dl_release_rx,
        up_entered_tx,
        up_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_dl_up_cas.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_inc_both");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed Ep02.nfo locally with newer mtime to trigger an overwrite upload alongside Ep01.nfo download.
    std::fs::write(strm_dir.join("Ep02.nfo"), "<local_newer_inc/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_both", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_both_2",
                    "changes": [
                        {
                            "fileId": "meta_dl_1",
                            "removed": false,
                            "file": {
                                "id": "meta_dl_1",
                                "name": "Ep01.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_shows"],
                                "size": "21",
                                "md5Checksum": "md5_dl_1",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_up_2",
                            "removed": false,
                            "file": {
                                "id": "meta_up_2",
                                "name": "Ep02.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_shows"],
                                "size": "14",
                                "md5Checksum": "old_cloud_md5_2",
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/meta_dl_1",
            get(|State(st): State<IncBothState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<inc_downloaded_nfo/>"
            }),
        )
        .route(
            "/upload/drive/v3/files/meta_up_2",
            patch(|State(st): State<IncBothState>| async move {
                let _ = st.up_entered_tx.send(true);
                let mut release_rx = st.up_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                Json(json!({
                    "id": "meta_up_2",
                    "name": "Ep02.nfo",
                    "parents": ["dir_shows"],
                    "mimeType": "text/xml",
                    "size": "18",
                    "md5Checksum": "committed_up_md5_2",
                    "modifiedTime": "2026-01-03T00:00:00Z"
                }))
            }),
        )
        .with_state(mock_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_inc_both", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_both".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BothDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_both_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_shows".into(),
            drive_id: "drv_inc_both".into(),
            parent_id: "drv_inc_both".into(),
            name: "Shows".into(),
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

    let mut task = make_test_meta_task("drv_inc_both", &strm_dir, &mount_dir);
    task.id = "task_inc_both".into();
    task.cloud_monitor_path = "/BothDrive/Shows".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.num_threads = 1;
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_both", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach metadata download barrier")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during incremental metadata download"
    );
    assert!(
        !strm_dir.join("Ep01.nfo").exists(),
        "downloaded metadata must stay staged until commit phase"
    );
    let _ = dl_release_tx.send(true);

    tokio::time::timeout(Duration::from_secs(5), up_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach metadata upload barrier")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during incremental metadata upload"
    );
    let _ = up_release_tx.send(true);

    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must finish after barriers release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_downloaded, 1);
    assert_eq!(reports[0].meta_uploaded, 1);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("Ep01.nfo")).unwrap(),
        "<inc_downloaded_nfo/>"
    );

    let updated_drive = db.get_drive("drv_inc_both").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_both_2");
    let nodes = db.list_all_drive_nodes("drv_inc_both").await.unwrap();
    let up_node = nodes.iter().find(|n| n.id == "meta_up_2").unwrap();
    assert_eq!(up_node.md5_checksum, "committed_up_md5_2");

    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(super::super::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up after incremental sync"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_sync_concurrent_folder_delete_during_download_does_not_recreate_folder() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct IncDelBarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let mock_state = IncDelBarrierState {
        dl_entered_tx,
        dl_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_del_safe.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_inc_delsafe");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_inc_ds", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_ds_2",
                    "changes": [
                        {
                            "fileId": "inc_show_mkv",
                            "removed": false,
                            "file": {
                                "id": "inc_show_mkv",
                                "name": "Ep01.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_show_del"],
                                "size": "1048576",
                                "md5Checksum": "md5_inc_mkv",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "inc_show_nfo",
                            "removed": false,
                            "file": {
                                "id": "inc_show_nfo",
                                "name": "Ep01.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_show_del"],
                                "size": "24",
                                "md5Checksum": "md5_inc_nfo",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/inc_show_nfo",
            get(|State(st): State<IncDelBarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<orphan_inc_metadata/>"
            }),
        )
        .with_state(mock_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_inc_ds", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_ds".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "IncDelSafeDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_ds_1".into(),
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
                id: "dir_shows".into(),
                drive_id: "drv_inc_ds".into(),
                parent_id: "drv_inc_ds".into(),
                name: "Shows".into(),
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
                id: "dir_show_del".into(),
                drive_id: "drv_inc_ds".into(),
                parent_id: "dir_shows".into(),
                name: "ShowDel".into(),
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

    let mut task = make_test_meta_task("drv_inc_ds", &strm_dir, &mount_dir);
    task.id = "task_inc_ds".into();
    task.cloud_monitor_path = "/IncDelSafeDrive/Shows".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_ds", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach unlocked metadata download")
        .unwrap();

    let show_dir = strm_dir.join("ShowDel");
    assert!(
        show_dir.is_dir(),
        "incremental pre-commit STRM creation must have created ShowDel before releasing fs_guard"
    );
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be free during incremental metadata download"
    );

    // Delete ShowDel while metadata download is paused outside strm_dir_locks.
    std::fs::remove_dir_all(&show_dir).unwrap();
    let _ = dl_release_tx.send(true);

    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must finish after download barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_downloaded, 0);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert!(
        !show_dir.exists(),
        "deleted folder must not be recreated when committing staged incremental metadata"
    );
    assert!(
        !show_dir.join("Ep01.nfo").exists(),
        "orphan metadata file must not remain after concurrent folder delete"
    );
    let updated_drive = db.get_drive("drv_inc_ds").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_ds_2");

    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(super::super::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up after skipping deleted parent"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
