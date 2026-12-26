use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use axum::http::StatusCode;
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[tokio::test]
async fn test_api_config_tasks_allowlist_and_unset_roots_policy() {
    // Part A: Explicit STRMFLOW_ALLOWED_LOCAL_ROOTS enforces confinement on PUT /api/config & POST/PUT /api/tasks
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allow_base = tmp.path().join("media_base");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allow_base).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();

    db.upsert_account(&GoogleAccount {
        id: "acc-pol".into(),
        name: "Test".into(),
        email: "t@example.com".into(),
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
    db.upsert_drive(&DriveRecord {
        drive_id: "drv-pol".into(),
        account_id: "acc-pol".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allow_base.clone()]);
    let import_root = coord
        .db
        .data_dir()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: vec![allow_base.clone()],
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root,
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    // PUT /api/config?restore=true rejects file_manager_roots outside allowlist
    let mut bad_cfg = db.load_config().unwrap();
    bad_cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-out".into(),
        name: "Out".into(),
        path: outside_dir.to_string_lossy().to_string(),
    });
    let r_cfg_out = client
        .put(format!("{}/api/config?restore=true", base))
        .json(&bad_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r_cfg_out.status(), reqwest::StatusCode::FORBIDDEN);

    // PUT /api/config rejects modified default_strm_output_root outside allowlist
    let mut bad_default_cfg = db.load_config().unwrap();
    bad_default_cfg.strm_defaults.default_strm_output_root =
        outside_dir.to_string_lossy().to_string();
    let r_def_out = client
        .put(format!("{}/api/config", base))
        .json(&bad_default_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r_def_out.status(), reqwest::StatusCode::FORBIDDEN);

    // PUT /api/config accepts valid non-existent subdir under allow_base
    let mut ok_cfg = db.load_config().unwrap();
    ok_cfg.strm_defaults.default_strm_output_root = allow_base
        .join("default_strm")
        .to_string_lossy()
        .to_string();
    let r_cfg_ok = client
        .put(format!("{}/api/config", base))
        .json(&ok_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r_cfg_ok.status(), reqwest::StatusCode::OK);

    // POST /api/tasks rejects strm_output_dir and local_mount_root outside allowlist
    let make_task = |strm_dir: String, mount_dir: String| SyncTask {
        id: "t-policy".into(),
        name: "PolicyTask".into(),
        enabled: true,
        drive_id: "drv-pol".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "drv-pol".into(),
        local_mount_root: mount_dir,
        strm_output_dir: strm_dir,
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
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
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };

    let r_task_bad_strm = client
        .post(format!("{}/api/tasks", base))
        .json(&make_task(
            outside_dir.to_string_lossy().to_string(),
            String::new(),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r_task_bad_strm.status(), reqwest::StatusCode::FORBIDDEN);

    let r_task_bad_mnt = client
        .post(format!("{}/api/tasks", base))
        .json(&make_task(
            allow_base.join("strm_ok").to_string_lossy().to_string(),
            outside_dir.to_string_lossy().to_string(),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r_task_bad_mnt.status(), reqwest::StatusCode::FORBIDDEN);

    // POST /api/tasks accepts non-existent strm_output_dir under allow_base, and initial /fm/compare-strm succeeds
    let initial_strm_dir = allow_base.join("new_task_strm");
    let r_task_ok = client
        .post(format!("{}/api/tasks", base))
        .json(&make_task(
            initial_strm_dir.to_string_lossy().to_string(),
            String::new(),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r_task_ok.status(), reqwest::StatusCode::OK);

    // PUT /api/tasks/:id rejects updating to outside_dir
    let r_task_put_bad = client
        .put(format!("{}/api/tasks/t-policy", base))
        .json(&make_task(
            outside_dir.to_string_lossy().to_string(),
            String::new(),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r_task_put_bad.status(), reqwest::StatusCode::FORBIDDEN);

    // Initial compare-strm against non-existent configured task strm_output_dir succeeds (not 403)
    let r_cmp = client
        .post(format!("{}/api/fm/compare-strm", base))
        .json(&json!({
            "drive_id": "drv-pol",
            "cloud_folder_id": "drv-pol",
            "local_strm_dir": initial_strm_dir.to_string_lossy(),
            "task_id": "t-policy"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_cmp.status(), reqwest::StatusCode::OK);

    server.abort();

    // Part B: Unset STRMFLOW_ALLOWED_LOCAL_ROOTS allows non-system, non-data_dir roots via POST /api/fm/roots
    let tmp2 = tempfile::tempdir().unwrap();
    let data_dir2 = tmp2.path().join("data");
    let custom_mount = tmp2.path().join("custom_rclone_mount");
    std::fs::create_dir_all(&data_dir2).unwrap();
    std::fs::create_dir_all(&custom_mount).unwrap();

    let db2 = crate::db::Database::open(&data_dir2.join("strmflow.db")).unwrap();
    let mut cfg2 = db2.load_config().unwrap();
    cfg2.auth.enabled = false;
    db2.save_config(&cfg2).await.unwrap();

    let coord2 = SyncCoordinator::new(
        db2,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let import_root2 = coord2
        .db
        .data_dir()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let (_shutdown_tx2, shutdown_rx2) = tokio::sync::watch::channel(false);
    let app2 = build_router(ApiState {
        coord: coord2,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root: import_root2,
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx: shutdown_rx2,
    });
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let _ = axum::serve(listener2, app2).await;
    });
    let base2 = format!("http://{}", addr2);

    // Legitimate custom mount succeeds when STRMFLOW_ALLOWED_LOCAL_ROOTS is unset
    let r_custom = client
        .post(format!("{}/api/fm/roots", base2))
        .json(&json!({ "name": "Rclone", "path": custom_mount.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_custom.status(), reqwest::StatusCode::OK);

    // Data dir and protected system roots are STILL rejected with 403
    let r_data2 = client
        .post(format!("{}/api/fm/roots", base2))
        .json(&json!({ "name": "Data", "path": data_dir2.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_data2.status(), reqwest::StatusCode::FORBIDDEN);

    #[cfg(unix)]
    {
        let r_sys2 = client
            .post(format!("{}/api/fm/roots", base2))
            .json(&json!({ "name": "Etc", "path": "/etc" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_sys2.status(), reqwest::StatusCode::FORBIDDEN);
    }
    #[cfg(windows)]
    {
        let r_sys2 = client
            .post(format!("{}/api/fm/roots", base2))
            .json(&json!({ "name": "CDrive", "path": "C:\\" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_sys2.status(), reqwest::StatusCode::FORBIDDEN);
    }

    server2.abort();
}

#[tokio::test]
async fn test_put_config_confines_log_dir_and_rejects_unallowed_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allow_base = tmp.path().join("allowed");
    let outside_dir = tmp.path().join("outside");
    let real_inside = allow_base.join("real_logs");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allow_base).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&real_inside).unwrap();

    let canary = outside_dir.join("canary.txt");
    std::fs::write(&canary, "do-not-touch").unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = true;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allow_base.clone()]);
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root: data_dir.clone(),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        allowed_local_roots: vec![allow_base.clone()],
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    // Reject logging.log_dir outside --allowed-local-roots
    let mut outside_cfg = db.load_config().unwrap();
    outside_cfg.logging.log_dir = outside_dir.to_string_lossy().to_string();
    let resp = client
        .put(format!("{}/api/config", base))
        .json(&outside_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
    assert!(canary.exists());

    // Reject logging.log_dir inside --data-dir
    for data_target in [data_dir.clone(), data_dir.join("logs")] {
        let mut data_cfg = db.load_config().unwrap();
        data_cfg.logging.log_dir = data_target.to_string_lossy().to_string();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&data_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
    }

    // Reject protected system path
    #[cfg(unix)]
    {
        let mut sys_cfg = db.load_config().unwrap();
        sys_cfg.logging.log_dir = "/etc".to_string();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&sys_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
    }

    // Reject symlinks (both pointing outside and pointing inside allowed root)
    #[cfg(unix)]
    {
        let link_out = allow_base.join("link_out");
        let link_in = allow_base.join("link_in");
        std::os::unix::fs::symlink(&outside_dir, &link_out).unwrap();
        std::os::unix::fs::symlink(&real_inside, &link_in).unwrap();

        for link in [&link_out, &link_in] {
            let raw = link.to_string_lossy().to_string();
            for candidate in [
                raw.clone(),
                format!("{}/", raw),
                format!("{}///", raw),
                format!("{}/.", raw),
            ] {
                let mut sym_cfg = db.load_config().unwrap();
                sym_cfg.logging.log_dir = candidate.clone();
                let resp = client
                    .put(format!("{}/api/config", base))
                    .json(&sym_cfg)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(
                    resp.status(),
                    reqwest::StatusCode::FORBIDDEN,
                    "expected symlink log_dir {} to be rejected with 403",
                    candidate
                );
            }
        }

        // Unchanged trailing-slash symlink persisted in DB must still be rejected on PUT /api/config
        let saved_before = db.load_config().unwrap();
        let mut tampered = saved_before.clone();
        tampered.logging.log_dir = format!("{}/", link_in.to_string_lossy());
        db.save_config(&tampered).await.unwrap();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&tampered)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            reqwest::StatusCode::FORBIDDEN,
            "expected unchanged trailing-slash symlink log_dir to be rejected with 403"
        );
        db.save_config(&saved_before).await.unwrap();
    }

    // Accept valid non-existent subdir inside --allowed-local-roots
    let valid_log_dir = allow_base.join("app_logs");
    let mut ok_cfg = db.load_config().unwrap();
    ok_cfg.logging.log_dir = valid_log_dir.to_string_lossy().to_string();
    let resp = client
        .put(format!("{}/api/config", base))
        .json(&ok_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    // 5b. Default `./logs` remains permitted even when --allowed-local-roots is configured
    let mut default_with_allowlist_cfg = db.load_config().unwrap();
    default_with_allowlist_cfg.logging.log_save_enabled = false;
    default_with_allowlist_cfg.logging.log_dir = "./logs".to_string();
    let resp = client
        .put(format!("{}/api/config", base))
        .json(&default_with_allowlist_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        reqwest::StatusCode::OK,
        "expected default ./logs to remain permitted when --allowed-local-roots is configured"
    );

    // Verify no strmflow-*.log was created in outside_dir and canary remains intact
    let outside_entries: Vec<String> = std::fs::read_dir(&outside_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(outside_entries, vec!["canary.txt".to_string()]);

    // Verify default relative `./logs` is accepted when --allowed-local-roots is unset
    let tmp_rel = tempfile::tempdir().unwrap();
    let rel_data_dir = tmp_rel.path().join("data");
    std::fs::create_dir_all(&rel_data_dir).unwrap();
    let db_rel = crate::db::Database::open(&rel_data_dir.join("strmflow.db")).unwrap();
    let mut rel_cfg = db_rel.load_config().unwrap();
    rel_cfg.auth.enabled = false;
    rel_cfg.logging.log_save_enabled = false;
    rel_cfg.logging.log_dir = tmp_rel.path().join("custom").to_string_lossy().to_string();
    db_rel.save_config(&rel_cfg).await.unwrap();

    let coord_rel = SyncCoordinator::new(
        db_rel.clone(),
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (_rel_tx, rel_rx) = tokio::sync::watch::channel(false);
    let state_rel = ApiState {
        coord: coord_rel.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root: rel_data_dir,
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        allowed_local_roots: Vec::new(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx: rel_rx,
    };
    let mut back_to_default = db_rel.load_config().unwrap();
    back_to_default.logging.log_dir = "./logs".to_string();
    let res_rel = put_config(State(state_rel), Json(back_to_default)).await;
    assert!(
        res_rel.is_ok(),
        "expected default relative ./logs to be accepted when allowlist is unset: {:?}",
        res_rel.err()
    );

    server.abort();
    coord.shutdown_log_writer().await;
    coord_rel.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_put_config_confines_mount_check_sign_file() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let rclone_dir = tmp.path().join("rclone");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_existing = outside_dir.join("secret.txt");
    let outside_missing = outside_dir.join("missing.txt");
    let inside_existing = allowed_dir.join(".mount_ok");
    let inside_missing = allowed_dir.join(".mount_missing");
    let rclone_existing = rclone_dir.join(".mount_ok");
    std::fs::write(&outside_existing, b"secret").unwrap();
    std::fs::write(&inside_existing, b"ok").unwrap();
    std::fs::write(&rclone_existing, b"ok").unwrap();

    let mut base_cfg = AppConfig::default();
    base_cfg.auth.enabled = false;
    base_cfg.file_manager_roots = vec![FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_dir.to_string_lossy().to_string(),
    }];
    // Pre-existing enabled rule saved before operator tightened STRMFLOW_ALLOWED_LOCAL_ROOTS
    base_cfg.mount_checks = vec![CloudStatusRule {
        id: "legacy".into(),
        name: "LegacyMount".into(),
        enabled: true,
        sign_file: outside_dir
            .join(".legacy_mount")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    }];

    let mut state = build_test_api_state(&data_dir, &base_cfg);
    state.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    state.coord.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    let app = build_router(state);

    let put_cfg = |app: Router, cfg: AppConfig| async move {
        let body = serde_json::to_vec(&cfg).unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        resp.status()
    };

    let make_rule = |sign_file: String| CloudStatusRule {
        id: "mc1".into(),
        name: "Mount1".into(),
        enabled: true,
        sign_file,
        sign_file_url: String::new(),
    };

    // Saving unrelated config changes with unchanged legacy mount_check succeeds (no lockout)
    let mut unrelated_cfg = base_cfg.clone();
    unrelated_cfg.google.qps_limit = 5.0;
    assert_eq!(put_cfg(app.clone(), unrelated_cfg).await, StatusCode::OK);

    // Disabled rule pointing outside allowlist (non-system, non-data-dir) does not block saving config
    let mut disabled_ok_cfg = base_cfg.clone();
    disabled_ok_cfg.mount_checks = vec![CloudStatusRule {
        id: "mc_dis".into(),
        name: "Disabled".into(),
        enabled: false,
        sign_file: outside_missing.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    }];
    assert_eq!(put_cfg(app.clone(), disabled_ok_cfg).await, StatusCode::OK);

    // 1b. Disabled rule pointing to --data-dir or protected system path is still rejected with 403
    let mut disabled_data_cfg = base_cfg.clone();
    disabled_data_cfg.mount_checks = vec![CloudStatusRule {
        id: "mc_dis_data".into(),
        name: "DisabledData".into(),
        enabled: false,
        sign_file: data_dir.join("strmflow.db").to_string_lossy().to_string(),
        sign_file_url: String::new(),
    }];
    assert_eq!(
        put_cfg(app.clone(), disabled_data_cfg).await,
        StatusCode::FORBIDDEN
    );

    // Path traversal rejected by validate_app_config with 400
    let mut traversal_cfg = base_cfg.clone();
    traversal_cfg.mount_checks = vec![make_rule(format!(
        "{}/../outside/secret.txt",
        allowed_dir.to_string_lossy()
    ))];
    assert_eq!(
        put_cfg(app.clone(), traversal_cfg).await,
        StatusCode::BAD_REQUEST
    );

    // New enabled rules pointing outside allowlist or to --data-dir rejected with 403
    for bad_path in [
        outside_existing.to_string_lossy().to_string(),
        outside_missing.to_string_lossy().to_string(),
        data_dir.join("strmflow.db").to_string_lossy().to_string(),
    ] {
        let mut bad_cfg = base_cfg.clone();
        bad_cfg.mount_checks = vec![make_rule(bad_path)];
        assert_eq!(put_cfg(app.clone(), bad_cfg).await, StatusCode::FORBIDDEN);
    }

    // Escaping and dangling symlinks (with and without trailing `/`) rejected with 403
    #[cfg(unix)]
    {
        let escape_link = allowed_dir.join("escape_cfg_link");
        let dangling_link = allowed_dir.join("dangling_cfg_link");
        std::os::unix::fs::symlink(&outside_existing, &escape_link).unwrap();
        std::os::unix::fs::symlink(&outside_missing, &dangling_link).unwrap();
        for bad_link in [
            escape_link.to_string_lossy().to_string(),
            format!("{}/", escape_link.to_string_lossy()),
            format!("{}/", dangling_link.to_string_lossy()),
        ] {
            let mut bad_cfg = base_cfg.clone();
            bad_cfg.mount_checks = vec![make_rule(bad_link)];
            assert_eq!(put_cfg(app.clone(), bad_cfg).await, StatusCode::FORBIDDEN);
        }
    }

    // Valid existing/missing sign files inside allowed_dir OR operator rclone_dir (not in file_manager_roots) accepted with 200
    for ok_path in [
        inside_existing.to_string_lossy().to_string(),
        inside_missing.to_string_lossy().to_string(),
        rclone_existing.to_string_lossy().to_string(),
        rclone_dir.join(".ready").to_string_lossy().to_string(),
    ] {
        let mut ok_cfg = base_cfg.clone();
        ok_cfg.mount_checks = vec![make_rule(ok_path)];
        assert_eq!(put_cfg(app.clone(), ok_cfg).await, StatusCode::OK);
    }
}

#[tokio::test]
async fn test_put_config_post_commit_diverged_log_dir_revalidates_off_worker() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_post_log");
    let log_dir_b = strm_tmp.path().join("logs_b");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&log_dir_b).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);

    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut req_a = redact_config(init_cfg.clone());
    req_a.server.debounce_seconds = 33;
    req_a.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();
    let state_a = state.clone();
    let handle_a = tokio::spawn(async move { put_config(State(state_a), Json(req_a)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_a.is_finished());

    // Update logging.log_dir directly via DB to simulate a concurrent commit completing before Request A.
    let log_dir_b_str = log_dir_b.to_string_lossy().to_string();
    let log_dir_for_db = log_dir_b_str.clone();
    state
        .coord
        .db
        .update_config(move |live| {
            live.logging.log_dir = log_dir_for_db;
            Ok(())
        })
        .await
        .unwrap();

    drop(held_permits);
    let Json(saved_a) = handle_a.await.unwrap().unwrap();
    assert_eq!(saved_a.server.debounce_seconds, 33);
    assert_eq!(saved_a.logging.log_dir, log_dir_b_str);
    assert_eq!(state.coord.logging_config().log_dir, log_dir_b_str);

    state.coord.shutdown_log_writer().await;
}
