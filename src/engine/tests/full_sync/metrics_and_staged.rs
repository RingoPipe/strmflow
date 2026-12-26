use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_stage_dir_guard_drop_removes_dir_via_spawn_blocking() {
    let tmp = tempfile::TempDir::new().unwrap();
    let stage_dir = tmp.path().join(".strmflow_stage_drop_test");
    std::fs::create_dir_all(stage_dir.join("nested")).unwrap();
    std::fs::write(stage_dir.join("nested").join("file.stage"), b"payload").unwrap();

    let guard = crate::engine::full_sync::StageDirGuard::new(stage_dir.clone());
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
        .run_task_full_sync_locked(crate::engine::full_sync::FullSyncLockedReq {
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
