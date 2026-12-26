use super::super::*;
use crate::db::Database;
use crate::engine::full_sync::PendingMetaDl;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::pool::ResolvedReadPool;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

    // Account 0 returns 429; pool rotates to healthy accounts 1 & 2 and finishes all 6 files.
    let outcome = coord
        .run_concurrent_meta_downloads(make_items("rot", 6), "drv_rl", &read_pool, 6, 0, None, None)
        .await;
    assert_eq!(outcome.downloaded, 6);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);

    // All accounts return 429; consecutive 429 errors trigger dynamic concurrency halving log.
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // Dry-run deduplicates duplicate dst candidates too.
    let (dry_stats, _) = coord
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
    assert_eq!(dry_stats.meta_downloaded, 1);
    assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 0);

    // Real incremental sync downloads only once, writes atomically, and emits 1 event.
    let (stats, pd) = coord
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

    // Direct call to run_concurrent_meta_downloads also defensively deduplicates duplicate dsts.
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
