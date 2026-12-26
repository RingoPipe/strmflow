use super::super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::pool::ResolvedReadPool;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &primary_acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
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
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &primary_acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay_arc,
            &mut shared_pool,
        )
        .await
        .unwrap();
    let (s2, _, _, _) = coord
        .apply_changes_to_task_with_pool(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task2,
                acc: &primary_acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay_arc,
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // Dry-run mode increments meta_downloaded without writing to disk or querying pool.
    db.reset_query_stats();
    let (dry_stats, dry_pd) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: true,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(dry_stats.meta_downloaded, 2);
    assert!(dry_pd.is_none());
    assert!(!strm_dir.join("ShowB/poster.jpg").exists());
    assert_eq!(db.query_stats().get_pool_calls, 0);

    // LocalMount mode copies metadata locally through the shared concurrent runner.
    task.meta_download_source = MetaDownloadSource::LocalMount;
    let (lm_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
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
