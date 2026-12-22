use super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[test]
fn test_secret_redaction_and_preserve_on_blank_update() {
    let acc = GoogleAccount {
        id: "acc1".into(),
        name: "Main".into(),
        email: "user@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "12345.apps.googleusercontent.com".into(),
        client_secret: "GOCSPX-secret".into(),
        refresh_token: "1//0refresh-secret".into(),
        sa_private_key: "-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----".into(),
        sa_project_id: "proj-1".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(5.0),
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let red_acc = redact_account(acc.clone());
    assert!(red_acc.client_id.is_empty());
    assert!(red_acc.client_secret.is_empty());
    assert!(red_acc.refresh_token.is_empty());
    assert!(red_acc.sa_private_key.is_empty());
    assert_eq!(red_acc.email, "u***r@example.com");
    assert_eq!(
        mask_email("alice.example99@gmail.com"),
        "ali***99@gmail.com"
    );
    assert_eq!(mask_email("ab@gmail.com"), "a***@gmail.com");

    let mut cfg = AppConfig::default();
    cfg.auth.password = "SuperSecretPwd".into();
    cfg.auth.api_token = "tok-12345".into();
    cfg.oauth_draft.client_id = "cid-abc".into();
    cfg.oauth_draft.client_secret = "csec-xyz".into();

    let red_cfg = redact_config(cfg.clone());
    assert!(red_cfg.auth.password.is_empty());
    assert!(red_cfg.auth.api_token.is_empty());
    assert!(red_cfg.oauth_draft.client_id.is_empty());
    assert!(red_cfg.oauth_draft.client_secret.is_empty());

    // Sending redacted/blank config back must preserve all existing secrets
    let merged = merge_preserved_config_secrets(red_cfg, &cfg);
    assert_eq!(merged.auth.password, "SuperSecretPwd");
    assert_eq!(merged.auth.api_token, "tok-12345");
    assert_eq!(merged.oauth_draft.client_id, "cid-abc");
    assert_eq!(merged.oauth_draft.client_secret, "csec-xyz");

    // Providing a new password hashes it and rotates api_token while keeping unrelated secrets
    let mut partial = redact_config(cfg.clone());
    partial.auth.password = "NewPwd999".into();
    let merged2 = merge_preserved_config_secrets(partial, &cfg);
    assert!(is_password_hashed(&merged2.auth.password));
    assert_ne!(merged2.auth.password, "NewPwd999");
    assert!(verify_password("NewPwd999", &merged2.auth.password));
    assert_ne!(merged2.auth.api_token, "tok-12345");
    assert!(!merged2.auth.api_token.is_empty());
    assert_eq!(merged2.oauth_draft.client_secret, "csec-xyz");
}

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

    // 2. PUT /api/config rejects modified default_strm_output_root outside allowlist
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

    // 3. PUT /api/config accepts valid non-existent subdir under allow_base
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

    // 4. POST /api/tasks rejects strm_output_dir and local_mount_root outside allowlist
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

    // 5. POST /api/tasks accepts non-existent strm_output_dir under allow_base, and initial /fm/compare-strm succeeds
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

#[test]
fn test_all_config_secret_fields_redaction_and_roundtrip_preservation() {
    let mut cfg = AppConfig::default();
    cfg.auth.password = "INERT_AUTH_PWD".into();
    cfg.auth.api_token = "INERT_API_TOKEN".into();
    cfg.oauth_draft.client_id = "INERT_OAUTH_CID".into();
    cfg.oauth_draft.client_secret = "INERT_OAUTH_CSEC".into();
    cfg.server.gd_webhook_secret = "INERT_GD_WEBHOOK_SECRET_MARKER".into();
    cfg.google.proxy_url = "http://proxyuser:INERT_PROXY_PASS@127.0.0.1:7890".into();
    cfg.emby_webhook.callback_secret = "INERT_EMBY_CB_SECRET_MARKER".into();
    cfg.moviepilot.host = "http://127.0.0.1:3000".into();
    cfg.moviepilot.api_key = "INERT_MOVIEPILOT_KEY_MARKER".into();
    cfg.moviepilot.clear_api_key = true;
    cfg.telegram.bot_token = "INERT_TG_BOT_TOKEN_MARKER".into();
    cfg.wechat.appsecret = "INERT_WECHAT_APPSECRET_MARKER".into();
    cfg.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY_MARKER".into();
    cfg.custom_notify.url = "http://127.0.0.1:9100/notify".into();
    cfg.custom_notify.headers.insert(
        "Authorization".into(),
        "Bearer INERT_CUSTOM_AUTH_MARKER".into(),
    );
    cfg.custom_notify
        .headers
        .insert("X-Api-Key".into(), "INERT_CUSTOM_APIKEY_MARKER".into());
    cfg.custom_notify
        .headers
        .insert("Content-Type".into(), "application/json".into());
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-1".into(),
        name: "Main Emby".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: "INERT_EMBY_API_KEY_MARKER".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc-1".into(),
        name: "Rclone 1".into(),
        enabled: true,
        host: "http://127.0.0.1:5572".into(),
        endpoint: "/vfs/refresh".into(),
        username: "rcuser".into(),
        password: "INERT_RCLONE_PASS_MARKER".into(),
        clear_password: false,
        timeout_seconds: 60,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al-1".into(),
        name: "Alist 1".into(),
        enabled: true,
        host: "http://127.0.0.1:5244".into(),
        token: "INERT_ALIST_TOKEN_MARKER".into(),
        timeout_seconds: 60,
        mappings: vec![],
        regex_mappings: vec![],
    });
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_TOKEN_MARKER".into());
    wh_headers.insert("X-Source".into(), "strmflow".into());
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh-1".into(),
        name: "Hook 1".into(),
        enabled: true,
        url: "http://127.0.0.1:9000/hook".into(),
        timeout_seconds: 60,
        secret: "INERT_WH_SECRET_MARKER".into(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });

    // 1. Redact config must strip all secrets while keeping non-secret fields intact
    let red = redact_config(cfg.clone());
    assert!(red.auth.password.is_empty());
    assert!(red.auth.api_token.is_empty());
    assert!(red.oauth_draft.client_id.is_empty());
    assert!(red.oauth_draft.client_secret.is_empty());
    assert!(red.server.gd_webhook_secret.is_empty());
    assert_eq!(red.google.proxy_url, "http://127.0.0.1:7890");
    assert!(red.emby_webhook.callback_secret.is_empty());
    assert!(red.moviepilot.api_key.is_empty());
    assert!(!red.moviepilot.clear_api_key);
    assert!(red.telegram.bot_token.is_empty());
    assert!(red.wechat.appsecret.is_empty());
    assert!(red.wechat.bot_webhook_key.is_empty());
    assert_eq!(red.custom_notify.headers.get("Authorization").unwrap(), "");
    assert_eq!(red.custom_notify.headers.get("X-Api-Key").unwrap(), "");
    assert_eq!(
        red.custom_notify.headers.get("Content-Type").unwrap(),
        "application/json"
    );
    assert!(red.emby_servers[0].api_key.is_empty());
    assert!(red.rclone_targets[0].password.is_empty());
    assert!(red.alist_targets[0].token.is_empty());
    assert!(red.outbound_webhooks[0].secret.is_empty());
    assert_eq!(
        red.outbound_webhooks[0]
            .headers
            .get("X-Webhook-Token")
            .unwrap(),
        ""
    );
    assert_eq!(
        red.outbound_webhooks[0].headers.get("X-Source").unwrap(),
        "strmflow"
    );

    let serialized = serde_json::to_string(&red).unwrap();
    for marker in [
        "INERT_AUTH_PWD",
        "INERT_API_TOKEN",
        "INERT_OAUTH_CID",
        "INERT_OAUTH_CSEC",
        "INERT_GD_WEBHOOK_SECRET_MARKER",
        "INERT_PROXY_PASS",
        "INERT_EMBY_CB_SECRET_MARKER",
        "INERT_MOVIEPILOT_KEY_MARKER",
        "INERT_TG_BOT_TOKEN_MARKER",
        "INERT_WECHAT_APPSECRET_MARKER",
        "INERT_WECHAT_BOT_KEY_MARKER",
        "INERT_CUSTOM_AUTH_MARKER",
        "INERT_CUSTOM_APIKEY_MARKER",
        "INERT_EMBY_API_KEY_MARKER",
        "INERT_RCLONE_PASS_MARKER",
        "INERT_ALIST_TOKEN_MARKER",
        "INERT_WH_SECRET_MARKER",
        "INERT_WH_HDR_TOKEN_MARKER",
    ] {
        assert!(
            !serialized.contains(marker),
            "redacted config must not contain {}",
            marker
        );
    }

    // 2. Round-trip saving redacted config preserves every stored secret
    let merged = merge_preserved_config_secrets(red.clone(), &cfg);
    assert_eq!(
        merged.server.gd_webhook_secret,
        "INERT_GD_WEBHOOK_SECRET_MARKER"
    );
    assert_eq!(
        merged.google.proxy_url,
        "http://proxyuser:INERT_PROXY_PASS@127.0.0.1:7890"
    );
    assert_eq!(
        merged.emby_webhook.callback_secret,
        "INERT_EMBY_CB_SECRET_MARKER"
    );
    assert_eq!(merged.moviepilot.api_key, "INERT_MOVIEPILOT_KEY_MARKER");
    assert!(!merged.moviepilot.clear_api_key);
    assert_eq!(merged.telegram.bot_token, "INERT_TG_BOT_TOKEN_MARKER");
    assert_eq!(merged.wechat.appsecret, "INERT_WECHAT_APPSECRET_MARKER");
    assert_eq!(merged.wechat.bot_webhook_key, "INERT_WECHAT_BOT_KEY_MARKER");
    assert_eq!(
        merged.custom_notify.headers.get("Authorization").unwrap(),
        "Bearer INERT_CUSTOM_AUTH_MARKER"
    );
    assert_eq!(
        merged.custom_notify.headers.get("X-Api-Key").unwrap(),
        "INERT_CUSTOM_APIKEY_MARKER"
    );
    assert_eq!(merged.emby_servers[0].api_key, "INERT_EMBY_API_KEY_MARKER");
    assert_eq!(
        merged.rclone_targets[0].password,
        "INERT_RCLONE_PASS_MARKER"
    );
    assert_eq!(merged.alist_targets[0].token, "INERT_ALIST_TOKEN_MARKER");
    assert_eq!(merged.outbound_webhooks[0].secret, "INERT_WH_SECRET_MARKER");
    assert_eq!(
        merged.outbound_webhooks[0]
            .headers
            .get("X-Webhook-Token")
            .unwrap(),
        "INERT_WH_HDR_TOKEN_MARKER"
    );

    // 3. Explicit clearing of proxy_url, optional secrets, and removing a sensitive header are respected
    let mut rotated_mp = red.clone();
    rotated_mp.moviepilot.api_key = "ROTATED_MOVIEPILOT_KEY".into();
    let merged_rotated_mp = merge_preserved_config_secrets(rotated_mp, &cfg);
    assert_eq!(
        merged_rotated_mp.moviepilot.api_key,
        "ROTATED_MOVIEPILOT_KEY"
    );
    assert!(!merged_rotated_mp.moviepilot.clear_api_key);

    let mut whitespace_mp = red.clone();
    whitespace_mp.moviepilot.api_key = "   \t  ".into();
    let merged_whitespace_mp = merge_preserved_config_secrets(whitespace_mp, &cfg);
    assert_eq!(
        merged_whitespace_mp.moviepilot.api_key,
        "INERT_MOVIEPILOT_KEY_MARKER"
    );

    let mut cleared = red;
    cleared.google.proxy_url.clear();
    cleared.custom_notify.headers.remove("X-Api-Key");
    cleared.moviepilot.api_key = "IGNORED_WHEN_CLEARING".into();
    cleared.moviepilot.clear_api_key = true;
    cleared.emby_servers[0].api_key = "ROTATED_EMBY_KEY".into();
    cleared.rclone_targets[0].clear_password = true;
    cleared.outbound_webhooks[0].clear_secret = true;
    let merged_cleared = merge_preserved_config_secrets(cleared, &cfg);
    assert!(merged_cleared.google.proxy_url.is_empty());
    assert!(!merged_cleared
        .custom_notify
        .headers
        .contains_key("X-Api-Key"));
    assert!(merged_cleared.moviepilot.api_key.is_empty());
    assert!(!merged_cleared.moviepilot.clear_api_key);
    assert_eq!(merged_cleared.emby_servers[0].api_key, "ROTATED_EMBY_KEY");
    assert!(merged_cleared.rclone_targets[0].password.is_empty());
    assert!(!merged_cleared.rclone_targets[0].clear_password);
    assert!(merged_cleared.outbound_webhooks[0].secret.is_empty());
    assert!(!merged_cleared.outbound_webhooks[0].clear_secret);
    // Unrelated secrets remain preserved
    assert_eq!(
        merged_cleared.telegram.bot_token,
        "INERT_TG_BOT_TOKEN_MARKER"
    );
    assert_eq!(
        merged_cleared.outbound_webhooks[0]
            .headers
            .get("X-Webhook-Token")
            .unwrap(),
        "INERT_WH_HDR_TOKEN_MARKER"
    );

    // 4. Proxy URL without credentials remains unchanged on redact
    assert_eq!(
        redact_proxy_url("http://127.0.0.1:7890"),
        "http://127.0.0.1:7890"
    );
    assert_eq!(
        redact_proxy_url("socks5h://proxy.internal:1080"),
        "socks5h://proxy.internal:1080"
    );
}

#[tokio::test]
async fn test_http_config_and_workflow_secret_redaction_and_rotation() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "test-admin-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    // Populate all secrets via PUT /api/config
    let mut updated_cfg = redact_config(init_cfg.clone());
    updated_cfg.server.gd_webhook_secret = "INERT_GD_WEBHOOK_SECRET_MARKER".into();
    updated_cfg.emby_webhook.callback_secret = "INERT_EMBY_CB_SECRET_MARKER".into();
    updated_cfg.telegram.bot_token = "INERT_TG_BOT_TOKEN_MARKER".into();
    updated_cfg.google.proxy_url = "http://u:INERT_PROXY_SECRET@127.0.0.1:7890".into();
    updated_cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-http-1".into(),
        name: "Emby HTTP".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: "INERT_EMBY_API_KEY_MARKER".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let put_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&updated_cfg).unwrap()))
        .unwrap();
    let put_resp = app.clone().oneshot(put_req).await.unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let put_body = String::from_utf8(
        to_bytes(put_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();

    let get_req = Request::builder()
        .method("GET")
        .uri("/api/config")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::empty())
        .unwrap();
    let get_resp = app.clone().oneshot(get_req).await.unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);
    let get_body = String::from_utf8(
        to_bytes(get_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();

    for marker in [
        "INERT_GD_WEBHOOK_SECRET_MARKER",
        "INERT_EMBY_CB_SECRET_MARKER",
        "INERT_TG_BOT_TOKEN_MARKER",
        "INERT_PROXY_SECRET",
        "INERT_EMBY_API_KEY_MARKER",
    ] {
        assert!(
            !put_body.contains(marker),
            "PUT /api/config leaked {}",
            marker
        );
        assert!(
            !get_body.contains(marker),
            "GET /api/config leaked {}",
            marker
        );
    }

    // Save unmodified GET /api/config response back to PUT /api/config
    let roundtrip_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(get_body))
        .unwrap();
    let roundtrip_resp = app.clone().oneshot(roundtrip_req).await.unwrap();
    assert_eq!(roundtrip_resp.status(), StatusCode::OK);

    // Verify SQLite still holds all original secrets intact
    let persisted = state.coord.db.load_config().unwrap();
    assert_eq!(
        persisted.server.gd_webhook_secret,
        "INERT_GD_WEBHOOK_SECRET_MARKER"
    );
    assert_eq!(
        persisted.emby_webhook.callback_secret,
        "INERT_EMBY_CB_SECRET_MARKER"
    );
    assert_eq!(persisted.telegram.bot_token, "INERT_TG_BOT_TOKEN_MARKER");
    assert_eq!(
        persisted.google.proxy_url,
        "http://u:INERT_PROXY_SECRET@127.0.0.1:7890"
    );
    assert_eq!(
        persisted.emby_servers[0].api_key,
        "INERT_EMBY_API_KEY_MARKER"
    );

    // Workflow creation returns token once; list & update redact it; rotate returns a new token
    let wf_payload = json!({
        "id": "wf-sec-test",
        "name": "Secret Workflow",
        "description": "",
        "enabled": true,
        "webhook_token": "INERT_WF_TOKEN_MARKER",
        "nodes": [{
            "id": "n1",
            "kind": "trigger_webhook",
            "label": "Webhook",
            "x": 0.0,
            "y": 0.0,
            "config": {},
            "on_error": "stop"
        }],
        "edges": []
    });
    let create_wf_req = Request::builder()
        .method("POST")
        .uri("/api/workflows")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&wf_payload).unwrap()))
        .unwrap();
    let create_wf_resp = app.clone().oneshot(create_wf_req).await.unwrap();
    assert_eq!(create_wf_resp.status(), StatusCode::OK);
    let created_wf: WorkflowDefinition = serde_json::from_slice(
        &to_bytes(create_wf_resp.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(created_wf.webhook_token, "INERT_WF_TOKEN_MARKER");

    // GET /api/workflows must redact webhook_token
    let list_wf_req = Request::builder()
        .method("GET")
        .uri("/api/workflows")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::empty())
        .unwrap();
    let list_wf_resp = app.clone().oneshot(list_wf_req).await.unwrap();
    assert_eq!(list_wf_resp.status(), StatusCode::OK);
    let list_wf_body = String::from_utf8(
        to_bytes(list_wf_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!list_wf_body.contains("INERT_WF_TOKEN_MARKER"));
    let listed: Vec<WorkflowDefinition> = serde_json::from_str(&list_wf_body).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].webhook_token.is_empty());

    // PUT /api/workflows/:id with blank webhook_token preserves existing token in DB and redacts response
    let mut wf_edit = listed[0].clone();
    wf_edit.name = "Updated Workflow".into();
    let upd_wf_req = Request::builder()
        .method("PUT")
        .uri("/api/workflows/wf-sec-test")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&wf_edit).unwrap()))
        .unwrap();
    let upd_wf_resp = app.clone().oneshot(upd_wf_req).await.unwrap();
    assert_eq!(upd_wf_resp.status(), StatusCode::OK);
    let upd_wf: WorkflowDefinition =
        serde_json::from_slice(&to_bytes(upd_wf_resp.into_body(), usize::MAX).await.unwrap())
            .unwrap();
    assert!(upd_wf.webhook_token.is_empty());
    assert_eq!(
        state
            .coord
            .db
            .get_workflow("wf-sec-test")
            .await
            .unwrap()
            .unwrap()
            .webhook_token,
        "INERT_WF_TOKEN_MARKER"
    );

    // POST /api/workflows/:id/rotate-token returns new non-empty token and persists it
    let rot_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-sec-test/rotate-token")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::empty())
        .unwrap();
    let rot_resp = app.clone().oneshot(rot_req).await.unwrap();
    assert_eq!(rot_resp.status(), StatusCode::OK);
    let rotated: WorkflowDefinition =
        serde_json::from_slice(&to_bytes(rot_resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert!(!rotated.webhook_token.is_empty());
    assert_ne!(rotated.webhook_token, "INERT_WF_TOKEN_MARKER");
    assert_eq!(
        state
            .coord
            .db
            .get_workflow("wf-sec-test")
            .await
            .unwrap()
            .unwrap()
            .webhook_token,
        rotated.webhook_token
    );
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

    // 1. Reject logging.log_dir outside --allowed-local-roots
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

    // 2. Reject logging.log_dir inside --data-dir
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

    // 3. Reject protected system path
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

    // 4. Reject symlinks (both pointing outside and pointing inside allowed root)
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

    // 5. Accept valid non-existent subdir inside --allowed-local-roots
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

    // 6. Verify default relative `./logs` is accepted when --allowed-local-roots is unset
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
async fn test_put_config_validates_cleanup_cron_and_reloads_log_filter() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "info".to_string();
    cfg.logging.cleanup_enabled = true;
    cfg.logging.cleanup_cron = "0 3 * * *".to_string();

    let reloaded_filters: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let reloaded_clone = Arc::clone(&reloaded_filters);
    let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
        reloaded_clone.lock().push(filter.to_string());
        Ok(())
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord = state.coord.with_log_filter_reloader(reloader);

    // Invalid cron expression must be rejected with 400 Bad Request
    let mut bad_cfg = cfg.clone();
    bad_cfg.logging.cleanup_cron = "not-a-valid-cron".to_string();
    let err = put_config(State(state.clone()), Json(bad_cfg))
        .await
        .unwrap_err();
    assert_eq!(err.0, StatusCode::BAD_REQUEST);
    assert!(reloaded_filters.lock().is_empty());

    // Valid cron + updated log_level must succeed, update cached LoggingConfig, and reload filter
    let mut good_cfg = cfg.clone();
    good_cfg.logging.log_level = "debug".to_string();
    good_cfg.logging.cleanup_cron = "15 4 * * *".to_string();
    let Json(saved) = put_config(State(state.clone()), Json(good_cfg))
        .await
        .unwrap();
    assert_eq!(saved.logging.log_level, "debug");
    assert_eq!(state.coord.logging_config().log_level, "debug");
    assert_eq!(state.coord.logging_config().cleanup_cron, "15 4 * * *");
    assert_eq!(*reloaded_filters.lock(), vec!["debug".to_string()]);

    // Switching to "quiet" reloads tracing filter to "warn"
    let mut quiet_cfg = cfg.clone();
    quiet_cfg.logging.log_level = "quiet".to_string();
    let _ = put_config(State(state.clone()), Json(quiet_cfg.clone()))
        .await
        .unwrap();
    assert_eq!(
        *reloaded_filters.lock(),
        vec!["debug".to_string(), "warn".to_string()]
    );

    // Saving config without changing log_level must not trigger a redundant reload
    let mut same_level_cfg = quiet_cfg;
    same_level_cfg.logging.retention_days = 14;
    let _ = put_config(State(state.clone()), Json(same_level_cfg))
        .await
        .unwrap();
    assert_eq!(state.coord.logging_config().retention_days, 14);
    assert_eq!(
        *reloaded_filters.lock(),
        vec!["debug".to_string(), "warn".to_string()]
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_rejects_invalid_log_level_and_respects_startup_override() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "info".to_string();

    let reloaded_filters: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let reloaded_clone = Arc::clone(&reloaded_filters);
    let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
        reloaded_clone.lock().push(filter.to_string());
        Ok(())
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord = state.coord.with_log_filter_reloader(reloader);

    // Invalid logging.log_level values must fail with 400 Bad Request before saving or reloading
    for invalid_level in ["", "   ", "verbose", "[[[invalid", "strmflow=notalevel"] {
        let mut bad_cfg = cfg.clone();
        bad_cfg.logging.log_level = invalid_level.to_string();
        let err = put_config(State(state.clone()), Json(bad_cfg))
            .await
            .unwrap_err();
        assert_eq!(
            err.0,
            StatusCode::BAD_REQUEST,
            "expected 400 for invalid log_level '{}'",
            invalid_level
        );
    }
    assert_eq!(state.coord.logging_config().log_level, "info");
    assert!(reloaded_filters.lock().is_empty());

    // Valid target=level directive is accepted and triggers live reload when no override is set
    let mut directive_cfg = cfg.clone();
    directive_cfg.logging.log_level = "strmflow=debug,tower_http=warn".to_string();
    let Json(saved) = put_config(State(state.clone()), Json(directive_cfg))
        .await
        .unwrap();
    assert_eq!(saved.logging.log_level, "strmflow=debug,tower_http=warn");
    assert_eq!(reloaded_filters.lock().len(), 1);

    // With an active startup override, valid PUT /api/config saves to SQLite/cache without reloading filter
    let mut override_state = state.clone();
    override_state.coord = override_state.coord.with_log_level_override("debug");
    let mut next_cfg = cfg.clone();
    next_cfg.logging.log_level = "error".to_string();
    let Json(saved_override) = put_config(State(override_state.clone()), Json(next_cfg))
        .await
        .unwrap();
    assert_eq!(saved_override.logging.log_level, "error");
    assert_eq!(override_state.coord.logging_config().log_level, "error");
    assert_eq!(
        reloaded_filters.lock().len(),
        1,
        "startup override must prevent EnvFilter reload on PUT /api/config"
    );

    state.coord.shutdown_log_writer().await;
}

#[test]
fn test_merge_preserved_config_secrets_regenerates_empty_gd_webhook_secret() {
    let mut existing = AppConfig::default();
    existing.server.gd_webhook_secret.clear();
    let mut incoming = AppConfig::default();
    incoming.server.gd_webhook_secret.clear();

    let merged = merge_preserved_config_secrets(incoming, &existing);
    assert!(
        !merged.server.gd_webhook_secret.trim().is_empty(),
        "empty gd_webhook_secret in both incoming and existing must be regenerated"
    );
    assert_eq!(merged.server.gd_webhook_secret.len(), 32);

    // Whitespace-only secrets must also be regenerated
    let mut existing_ws = AppConfig::default();
    existing_ws.server.gd_webhook_secret = "   ".to_string();
    let mut incoming_ws = AppConfig::default();
    incoming_ws.server.gd_webhook_secret = " \t ".to_string();

    let merged_ws = merge_preserved_config_secrets(incoming_ws, &existing_ws);
    assert!(
        !merged_ws.server.gd_webhook_secret.trim().is_empty(),
        "whitespace-only gd_webhook_secret must be regenerated"
    );
    assert_eq!(merged_ws.server.gd_webhook_secret.len(), 32);
}

#[tokio::test]
async fn test_http_put_config_validation_rejects_invalid_bounds_urls_and_paths() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let base_cfg = db.load_config().unwrap();
    let token = base_cfg.auth.api_token.clone();

    type ConfigMutator = fn(&mut AppConfig);
    let invalid_cases: Vec<(&str, ConfigMutator)> = vec![
        ("qps_limit too low", |c| c.google.qps_limit = 0.0),
        ("qps_limit too high", |c| c.google.qps_limit = 5000.0),
        ("debounce_seconds out of bounds", |c| {
            c.server.debounce_seconds = 100_000
        }),
        ("rclone_wait_seconds out of bounds", |c| {
            c.server.rclone_wait_seconds = 10_000
        }),
        ("log_max_size_mb zero", |c| c.logging.log_max_size_mb = 0),
        ("retention_days zero", |c| c.logging.retention_days = 0),
        ("public_url invalid scheme", |c| {
            c.server.public_url = "file:///etc/passwd".into()
        }),
        ("google proxy_url invalid scheme", |c| {
            c.google.proxy_url = "ftp://proxy.local:21".into()
        }),
        ("emby host invalid scheme", |c| {
            c.emby_servers.push(EmbyServerConfig {
                id: "e1".into(),
                name: "BadEmby".into(),
                enabled: true,
                host: "javascript:alert(1)".into(),
                public_host: String::new(),
                api_key: "k".into(),
                time_delay: 1,
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                sync_subtitles_via_strm_assistant: false,
                path_mappings: vec![],
            });
        }),
        ("rclone host invalid scheme", |c| {
            c.rclone_targets.push(RcloneTarget {
                id: "rc1".into(),
                name: "BadRclone".into(),
                enabled: true,
                host: "file:///etc/shadow".into(),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 10,
                wait_sync: false,
                regex_mappings: vec![],
                mappings: vec![],
            });
        }),
        ("alist host invalid scheme", |c| {
            c.alist_targets.push(AlistTarget {
                id: "al1".into(),
                name: "BadAlist".into(),
                enabled: true,
                host: "gopher://127.0.0.1:70".into(),
                token: String::new(),
                timeout_seconds: 60,
                regex_mappings: vec![],
                mappings: vec![],
            });
        }),
        ("outbound webhook invalid scheme", |c| {
            c.outbound_webhooks.push(OutboundWebhookConfig {
                id: "wh1".into(),
                name: "BadHook".into(),
                enabled: true,
                url: "ftp://example.com/hook".into(),
                timeout_seconds: 60,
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
        }),
        ("default_cloud_base_url control chars", |c| {
            c.strm_defaults.default_cloud_base_url = "smb://nas.local/media\n/etc/passwd".into()
        }),
        ("default_strm_output_root traversal", |c| {
            c.strm_defaults.default_strm_output_root = "/tmp/../etc".into()
        }),
        ("log_dir traversal", |c| {
            c.logging.log_dir = "../../etc".into()
        }),
        ("file_manager_roots traversal", |c| {
            c.file_manager_roots.push(FileManagerRoot {
                id: "fm1".into(),
                name: "BadRoot".into(),
                path: "/data/../secret".into(),
            });
        }),
    ];

    for (label, mutate) in invalid_cases {
        let mut candidate = base_cfg.clone();
        mutate(&mut candidate);
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&candidate).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/config must reject {} with 400",
            label
        );
    }

    // Valid config update succeeds with 200 (including custom media-player scheme and zero logging bounds when disabled)
    let mut valid_update = redact_config(base_cfg.clone());
    valid_update.google.qps_limit = 8.0;
    valid_update.server.public_url = "https://strmflow.example.com".into();
    valid_update.strm_defaults.default_cloud_base_url = "smb://nas.local/media".into();
    valid_update.logging.log_save_enabled = false;
    valid_update.logging.log_max_size_mb = 0;
    valid_update.logging.cleanup_enabled = false;
    valid_update.logging.retention_days = 0;
    let ok_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&valid_update).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let saved = db.load_config().unwrap();
    assert_eq!(saved.google.qps_limit, 8.0);
    assert_eq!(
        saved.strm_defaults.default_cloud_base_url,
        "smb://nas.local/media"
    );
    assert_eq!(saved.auth.api_token, token);
}

#[tokio::test]
async fn test_put_config_enforces_outbound_policy_on_google_proxy_url() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut base_cfg = AppConfig::default();
    base_cfg.auth.enabled = true;
    base_cfg.auth.api_token = "proxy-policy-admin-token".into();
    let state = build_test_api_state(tmp.path(), &base_cfg);
    let app = build_router(state.clone());

    // 1. Cloud metadata proxy URLs are rejected unconditionally even when block_private_outbound is false
    for bad_proxy in [
        "http://169.254.169.254:80",
        "socks5://169.254.169.254:1080",
        "http://[fd00:ec2::254]:80",
        "http://metadata.google.internal:80",
    ] {
        let mut cfg = base_cfg.clone();
        cfg.server.block_private_outbound = false;
        cfg.google.proxy_url = bad_proxy.to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                    .body(Body::from(serde_json::to_vec(&cfg).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/config must unconditionally reject metadata proxy '{}'",
            bad_proxy
        );
    }

    // 2. Strict mode rejects loopback and private-IP proxy URLs unless allowlisted
    for strict_bad_proxy in [
        "http://127.0.0.1:7890",
        "http://localhost:7890",
        "http://10.0.0.1:7890",
        "socks5h://192.168.1.10:1080",
    ] {
        let mut cfg = base_cfg.clone();
        cfg.server.block_private_outbound = true;
        cfg.server.outbound_allowlist.clear();
        cfg.google.proxy_url = strict_bad_proxy.to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                    .body(Body::from(serde_json::to_vec(&cfg).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/config in strict mode must reject proxy '{}'",
            strict_bad_proxy
        );
    }

    // 3. Strict mode accepts explicitly allowlisted private proxy URL
    let mut allowed_cfg = base_cfg.clone();
    allowed_cfg.server.block_private_outbound = true;
    allowed_cfg.server.outbound_allowlist = vec!["192.168.1.10".to_string()];
    allowed_cfg.google.proxy_url = "socks5h://192.168.1.10:1080".to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                .body(Body::from(serde_json::to_vec(&allowed_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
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

    // 0. Saving unrelated config changes with unchanged legacy mount_check succeeds (no lockout)
    let mut unrelated_cfg = base_cfg.clone();
    unrelated_cfg.google.qps_limit = 5.0;
    assert_eq!(put_cfg(app.clone(), unrelated_cfg).await, StatusCode::OK);

    // 1. Disabled rule pointing outside allowlist (non-system, non-data-dir) does not block saving config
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

    // 2. Path traversal rejected by validate_app_config with 400
    let mut traversal_cfg = base_cfg.clone();
    traversal_cfg.mount_checks = vec![make_rule(format!(
        "{}/../outside/secret.txt",
        allowed_dir.to_string_lossy()
    ))];
    assert_eq!(
        put_cfg(app.clone(), traversal_cfg).await,
        StatusCode::BAD_REQUEST
    );

    // 3. New enabled rules pointing outside allowlist or to --data-dir rejected with 403
    for bad_path in [
        outside_existing.to_string_lossy().to_string(),
        outside_missing.to_string_lossy().to_string(),
        data_dir.join("strmflow.db").to_string_lossy().to_string(),
    ] {
        let mut bad_cfg = base_cfg.clone();
        bad_cfg.mount_checks = vec![make_rule(bad_path)];
        assert_eq!(put_cfg(app.clone(), bad_cfg).await, StatusCode::FORBIDDEN);
    }

    // 4. Escaping and dangling symlinks (with and without trailing `/`) rejected with 403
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

    // 5. Valid existing/missing sign files inside allowed_dir OR operator rclone_dir (not in file_manager_roots) accepted with 200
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

#[test]
fn test_target_origin_matches_and_wechat_default_origin() {
    // Default port normalization and case/path/query invariance
    assert!(target_origin_matches("http://host:80", "http://host"));
    assert!(target_origin_matches(
        "http://HOST:80/a/b?x=1",
        "http://host/c"
    ));
    assert!(target_origin_matches(
        "https://host:443/hook",
        "https://HOST"
    ));
    assert!(target_origin_matches(
        "http://127.0.0.1:8096/emby",
        "http://127.0.0.1:8096/"
    ));
    assert!(target_origin_matches(
        "http://[::1]:8096/emby",
        "http://[::1]:8096"
    ));

    // Scheme, host, and port mismatches fail closed
    assert!(!target_origin_matches("https://host", "http://host"));
    assert!(!target_origin_matches("http://host:81", "http://host"));
    assert!(!target_origin_matches("https://host:8443", "https://host"));
    assert!(!target_origin_matches("http://other.local", "http://host"));
    assert!(!target_origin_matches(
        "http://127.0.0.1:8097",
        "http://127.0.0.1:8096"
    ));

    // Empty, whitespace, invalid, control-char, or non-http(s) URLs fail closed
    assert!(!target_origin_matches("", ""));
    assert!(!target_origin_matches("   ", "http://host"));
    assert!(!target_origin_matches("http://host", ""));
    assert!(!target_origin_matches("not-a-url", "not-a-url"));
    assert!(!target_origin_matches("ftp://host:21", "ftp://host:21"));
    assert!(!target_origin_matches(
        "http://host\r\n/path",
        "http://host"
    ));

    // WeChat proxy_url treats empty consistently as https://qyapi.weixin.qq.com
    assert!(wechat_origin_matches("", ""));
    assert!(wechat_origin_matches("", "https://qyapi.weixin.qq.com"));
    assert!(wechat_origin_matches(
        "https://qyapi.weixin.qq.com:443/",
        ""
    ));
    assert!(wechat_origin_matches(
        "https://proxy.corp.local:443/prefix",
        "https://proxy.corp.local"
    ));
    assert!(!wechat_origin_matches("", "https://proxy.corp.local"));
    assert!(!wechat_origin_matches("https://proxy.corp.local", ""));
    assert!(!wechat_origin_matches(
        "http://qyapi.weixin.qq.com",
        "https://qyapi.weixin.qq.com"
    ));
    assert!(!wechat_origin_matches("invalid-url", ""));
}

#[test]
fn test_merge_preserved_config_secrets_binds_secrets_to_target_origin() {
    let mut stored = AppConfig::default();
    stored.wechat.proxy_url = String::new(); // effective https://qyapi.weixin.qq.com
    stored.wechat.appsecret = "INERT_WECHAT_APPSECRET".into();
    stored.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY".into();
    stored.custom_notify.url = "http://notify.local/v1".into();
    stored
        .custom_notify
        .headers
        .insert("Authorization".into(), "Bearer INERT_CUSTOM_TOKEN".into());
    stored
        .custom_notify
        .headers
        .insert("X-Source".into(), "strmflow".into());
    stored.moviepilot.host = "http://moviepilot.local:80".into();
    stored.moviepilot.api_key = "INERT_MOVIEPILOT_KEY".into();
    stored.emby_servers.push(EmbyServerConfig {
        id: "emby-1".into(),
        name: "Emby".into(),
        enabled: true,
        host: "http://emby.local:80".into(),
        public_host: String::new(),
        api_key: "INERT_EMBY_KEY".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    stored.rclone_targets.push(RcloneTarget {
        id: "rc-1".into(),
        name: "Rclone".into(),
        enabled: true,
        host: "https://rclone.local:443/rc".into(),
        endpoint: "/vfs/refresh".into(),
        username: "rcuser".into(),
        password: "INERT_RCLONE_PASS".into(),
        clear_password: false,
        timeout_seconds: 60,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    });
    stored.alist_targets.push(AlistTarget {
        id: "al-1".into(),
        name: "Alist".into(),
        enabled: true,
        host: "http://alist.local:5244".into(),
        token: "INERT_ALIST_TOKEN".into(),
        timeout_seconds: 60,
        mappings: vec![],
        regex_mappings: vec![],
    });
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_TOKEN".into());
    wh_headers.insert("X-Custom".into(), "plain".into());
    stored.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh-1".into(),
        name: "Hook".into(),
        enabled: true,
        url: "https://hook.local/events".into(),
        timeout_seconds: 60,
        secret: "INERT_WH_SECRET".into(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });

    // 1. Same normalized origin (including default port normalization and path changes) preserves secrets
    let mut same_origin = redact_config(stored.clone());
    same_origin.wechat.proxy_url = "https://QYAPI.WEIXIN.QQ.COM:443/".into();
    same_origin.custom_notify.url = "http://NOTIFY.LOCAL:80/v2/send".into();
    same_origin.moviepilot.host = "http://MOVIEPILOT.LOCAL/sub/".into();
    same_origin.emby_servers[0].host = "http://emby.local/emby".into();
    same_origin.emby_servers[0].name = "Renamed Emby".into();
    same_origin.rclone_targets[0].host = "https://rclone.local".into();
    same_origin.alist_targets[0].host = "http://ALIST.LOCAL:5244/api".into();
    same_origin.outbound_webhooks[0].url = "https://hook.local:443/v2/events".into();

    let merged_same = merge_preserved_config_secrets(same_origin, &stored);
    assert_eq!(merged_same.wechat.appsecret, "INERT_WECHAT_APPSECRET");
    assert_eq!(merged_same.wechat.bot_webhook_key, "INERT_WECHAT_BOT_KEY");
    assert_eq!(
        merged_same
            .custom_notify
            .headers
            .get("Authorization")
            .unwrap(),
        "Bearer INERT_CUSTOM_TOKEN"
    );
    assert_eq!(merged_same.moviepilot.api_key, "INERT_MOVIEPILOT_KEY");
    assert_eq!(merged_same.emby_servers[0].api_key, "INERT_EMBY_KEY");
    assert_eq!(merged_same.rclone_targets[0].password, "INERT_RCLONE_PASS");
    assert_eq!(merged_same.alist_targets[0].token, "INERT_ALIST_TOKEN");
    assert_eq!(merged_same.outbound_webhooks[0].secret, "INERT_WH_SECRET");
    assert_eq!(
        merged_same.outbound_webhooks[0]
            .headers
            .get("X-Webhook-Token")
            .unwrap(),
        "INERT_WH_HDR_TOKEN"
    );

    // 2. Changed scheme, host, or port must NOT reuse stored secrets or sensitive headers
    let mut changed_origin = redact_config(stored.clone());
    changed_origin.wechat.proxy_url = "https://attacker.example".into(); // host change
    changed_origin.custom_notify.url = "https://notify.local/v1".into(); // scheme change
    changed_origin.moviepilot.host = "http://moviepilot.local:3000".into(); // port change
    changed_origin.emby_servers[0].host = "http://emby.local:8096".into(); // port change
    changed_origin.rclone_targets[0].host = "http://rclone.local:443/rc".into(); // scheme change
    changed_origin.alist_targets[0].host = "http://attacker.example:5244".into(); // host change
    changed_origin.outbound_webhooks[0].url = "https://hook.local:8443/events".into(); // port change

    let merged_changed = merge_preserved_config_secrets(changed_origin, &stored);
    assert!(merged_changed.wechat.appsecret.is_empty());
    assert!(merged_changed.wechat.bot_webhook_key.is_empty());
    assert_eq!(
        merged_changed
            .custom_notify
            .headers
            .get("Authorization")
            .unwrap(),
        ""
    );
    assert_eq!(
        merged_changed
            .custom_notify
            .headers
            .get("X-Source")
            .unwrap(),
        "strmflow"
    );
    assert!(merged_changed.moviepilot.api_key.is_empty());
    assert!(merged_changed.emby_servers[0].api_key.is_empty());
    assert!(merged_changed.rclone_targets[0].password.is_empty());
    assert!(merged_changed.alist_targets[0].token.is_empty());
    assert!(merged_changed.outbound_webhooks[0].secret.is_empty());
    assert_eq!(
        merged_changed.outbound_webhooks[0]
            .headers
            .get("X-Webhook-Token")
            .unwrap(),
        ""
    );
    assert_eq!(
        merged_changed.outbound_webhooks[0]
            .headers
            .get("X-Custom")
            .unwrap(),
        "plain"
    );

    // MoviePilot scheme and host changes must also clear the stored api_key
    for mismatched_mp_host in [
        "https://moviepilot.local:80",
        "http://attacker.example:80",
        "http://moviepilot.local:3000",
    ] {
        let mut mp_changed = redact_config(stored.clone());
        mp_changed.moviepilot.host = mismatched_mp_host.into();
        let merged_mp = merge_preserved_config_secrets(mp_changed, &stored);
        assert!(
            merged_mp.moviepilot.api_key.is_empty(),
            "mismatched MoviePilot host {} must clear stored api_key",
            mismatched_mp_host
        );
    }

    // 3. Explicit new secret supplied alongside origin change is kept
    let mut rotated = redact_config(stored.clone());
    rotated.moviepilot.host = "https://new-mp.local:3000".into();
    rotated.moviepilot.api_key = "NEW_MOVIEPILOT_KEY".into();
    rotated.emby_servers[0].host = "http://new-emby.local:8096".into();
    rotated.emby_servers[0].api_key = "NEW_EMBY_KEY".into();
    let merged_rotated = merge_preserved_config_secrets(rotated, &stored);
    assert_eq!(merged_rotated.moviepilot.api_key, "NEW_MOVIEPILOT_KEY");
    assert_eq!(merged_rotated.emby_servers[0].api_key, "NEW_EMBY_KEY");
}

#[test]
fn test_validate_app_config_gd_webhook_path_unit() {
    let base_cfg = AppConfig::default();

    // Valid paths
    for valid in ["/gd-webhook", "/custom-hook", "/hooks/gd/v1", "/api-hook"] {
        let mut cfg = base_cfg.clone();
        cfg.server.gd_webhook_path = valid.to_string();
        assert!(
            validate_app_config(&cfg).is_ok(),
            "expected valid gd_webhook_path '{}' to pass",
            valid
        );
    }

    // Invalid paths: missing leading slash, root, empty segments, backslashes, %, control chars,
    // whitespace, ?, #, dot segments, reserved prefixes
    for invalid in [
        "",
        "/",
        "///",
        "//gd-webhook",
        "/gd-webhook/",
        "/a//b",
        "/\\api/config",
        "/gd\\webhook",
        "/.",
        "/a/./b",
        "/%2e%2e/api",
        "/%61pi",
        "gd-webhook",
        " /gd-webhook",
        "/gd-webhook ",
        "/gd webhook",
        "/gd-webhook\t",
        "/gd-webhook\r\n",
        "/gd-webhook\0",
        "/gd-webhook?foo=bar",
        "/gd-webhook#frag",
        "/../gd-webhook",
        "/gd-webhook/../other",
        "/gd-webhook/..",
        "/api",
        "/api/config",
        "/API/config",
        "//api/config",
        "/healthz",
        "/healthz/live",
        "/readyz",
        "/metrics",
        "/oauth",
        "/oauth/callback",
        "/webhooks",
        "/webhooks/emby",
    ] {
        let mut cfg = base_cfg.clone();
        cfg.server.gd_webhook_path = invalid.to_string();
        assert!(
            validate_app_config(&cfg).is_err(),
            "expected invalid gd_webhook_path {:?} to be rejected",
            invalid
        );
    }
}

#[tokio::test]
async fn test_http_put_config_validates_gd_webhook_path() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let base_cfg = db.load_config().unwrap();
    let token = base_cfg.auth.api_token.clone();

    for invalid in [
        "no-slash",
        "/",
        "///",
        "/\\api/config",
        "/a/./b",
        "/%2e%2e/api",
        "/gd webhook",
        "/gd?x=1",
        "/gd#h",
        "/a/../b",
        "/api/hook",
        "/metrics",
    ] {
        let mut candidate = redact_config(base_cfg.clone());
        candidate.server.gd_webhook_path = invalid.to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&candidate).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/config must reject gd_webhook_path '{}'",
            invalid
        );
    }

    for valid in ["/custom-hook", "/gd-webhook"] {
        let mut candidate = redact_config(base_cfg.clone());
        candidate.server.gd_webhook_path = valid.to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&candidate).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "PUT /api/config must accept valid gd_webhook_path '{}'",
            valid
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_respects_blocking_fs_semaphore() {
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let work_tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let valid_root = work_tmp.path().join("media_root");
    std::fs::create_dir_all(&valid_root).unwrap();
    let mut candidate = redact_config(cfg);
    candidate.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: valid_root.to_string_lossy().to_string(),
    });
    let body = serde_json::to_string(&candidate).unwrap();

    let mut handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "put_config must wait when blocking_fs_semaphore is exhausted"
    );

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("put_config must complete once blocking_fs_semaphore permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_respects_login_verify_semaphore_only_when_hashing_new_password() {
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("InitialSecret-001!");
    cfg.auth.api_token = "cfg-sem-token-001".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let sem = Arc::clone(&state.login_verify_semaphore);
    let app = build_router(state);

    let held_permits = sem
        .acquire_many_owned(LOGIN_VERIFY_CONCURRENCY as u32)
        .await
        .expect("acquire all login_verify_semaphore permits");

    // Unchanged password must succeed even while login_verify_semaphore is saturated.
    let unchanged = redact_config(cfg.clone());
    let unchanged_resp = tokio::time::timeout(
        Duration::from_secs(2),
        app.clone().oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&unchanged).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config with unchanged password must not block on login_verify_semaphore")
    .unwrap();
    assert_eq!(unchanged_resp.status(), StatusCode::OK);

    // New plaintext password must fail fast with 429 while login_verify_semaphore is saturated.
    let mut new_pw_cfg = redact_config(cfg.clone());
    new_pw_cfg.auth.password = "RotatedSecret-002!".to_string();
    let saturated_resp = tokio::time::timeout(
        Duration::from_secs(2),
        app.clone().oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&new_pw_cfg).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config with saturated login_verify_semaphore must return 429 immediately")
    .unwrap();
    assert_eq!(saturated_resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // Releasing permits allows plaintext password update to succeed.
    drop(held_permits);
    let ok_resp = tokio::time::timeout(
        Duration::from_secs(5),
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&new_pw_cfg).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config must complete once login_verify_semaphore permits are released")
    .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_legacy_partial_backup_preserves_secrets() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let media_tmp = tempfile::TempDir::new().unwrap();
    let valid_root = media_tmp.path().join("media_root");
    std::fs::create_dir_all(&valid_root).unwrap();

    let mut existing = AppConfig::default();
    existing.logging.log_save_enabled = false;
    existing.auth.enabled = true;
    existing.auth.username = "admin".to_string();
    existing.auth.password = hash_password("ExistingSecret-123");
    existing.auth.api_token = "existing-api-token-999".to_string();
    existing.server.gd_webhook_secret = "existing-gd-webhook-secret".to_string();
    existing.emby_webhook.callback_secret = "existing-emby-callback-secret".to_string();
    existing.emby_servers.push(EmbyServerConfig {
        id: "emby-1".to_string(),
        name: "Main Emby".to_string(),
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "existing-emby-api-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });

    let state = build_test_api_state(tmp.path(), &existing);
    let coord = state.coord.clone();
    let app = build_router(state);

    let legacy_backup = json!({
        "auth": {
            "username": "admin"
        },
        "server": {
            "public_url": "https://restore.example.com"
        },
        "logging": {
            "log_save_enabled": false
        },
        "emby_webhook": {
            "sync_delete_exclude_dirs": "/Keep"
        },
        "emby_servers": [
            {
                "id": "emby-1",
                "name": "Main Emby",
                "enabled": true,
                "host": "http://127.0.0.1:8096"
            }
        ],
        "outbound_webhooks": [
            {
                "id": "wh-legacy",
                "name": "Legacy Webhook",
                "enabled": true,
                "url": "http://127.0.0.1:9999/hook"
            }
        ],
        "mount_checks": [
            {
                "id": "chk-legacy",
                "name": "Mount A"
            }
        ],
        "file_manager_roots": [
            {
                "path": valid_root.to_string_lossy()
            }
        ]
    });

    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer existing-api-token-999")
                .body(Body::from(legacy_backup.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let saved = coord.db.load_config().unwrap();
    assert!(saved.auth.enabled);
    assert_eq!(saved.auth.username, "admin");
    assert_eq!(saved.auth.password, existing.auth.password);
    assert_eq!(saved.auth.api_token, "existing-api-token-999");

    assert_eq!(saved.server.public_url, "https://restore.example.com");
    assert_eq!(saved.server.gd_webhook_path, "/gd-webhook");
    assert_eq!(saved.server.gd_webhook_secret, "existing-gd-webhook-secret");

    assert_eq!(saved.logging.log_level, "info");
    assert!(!saved.logging.log_save_enabled);
    assert_eq!(saved.logging.log_dir, "./logs");
    assert_eq!(saved.logging.log_max_size_mb, 10);
    assert!(saved.logging.cleanup_enabled);
    assert_eq!(saved.logging.retention_days, 7);
    assert_eq!(saved.logging.cleanup_cron, "0 3 * * *");

    assert_eq!(
        saved.emby_webhook.callback_secret,
        "existing-emby-callback-secret"
    );
    assert!(saved.emby_webhook.push_library_new_to_notify);
    assert!(!saved.emby_webhook.sync_delete_enabled);
    assert_eq!(saved.emby_webhook.sync_delete_exclude_dirs, "/Keep");

    assert_eq!(saved.emby_servers.len(), 1);
    assert_eq!(saved.emby_servers[0].api_key, "existing-emby-api-key");

    assert_eq!(saved.outbound_webhooks.len(), 1);
    assert_eq!(saved.outbound_webhooks[0].format, WebhookFormat::NativeJson);

    assert_eq!(saved.mount_checks.len(), 1);
    assert!(saved.mount_checks[0].enabled);

    assert_eq!(saved.file_manager_roots.len(), 1);
    assert!(saved.file_manager_roots[0].id.is_empty());
    assert!(saved.file_manager_roots[0].name.is_empty());
    assert_eq!(
        saved.file_manager_roots[0].path,
        valid_root.to_string_lossy().as_ref()
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_preserves_oauth_draft_and_restore_query_updates_it() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "oauth-draft-guard-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    // Capture a stale config snapshot before generating an OAuth URL.
    let mut stale_settings_cfg = redact_config(init_cfg.clone());
    stale_settings_cfg.google.qps_limit = 7.5;
    stale_settings_cfg.oauth_draft.account_remark = "Stale Remark".into();
    stale_settings_cfg.oauth_draft.redirect_uri = "https://stale.example.com/callback".into();
    stale_settings_cfg.oauth_draft.scope_mode = "readonly".into();

    // Generate an OAuth URL to persist a fresh oauth_draft in SQLite.
    let oauth_req_body = json!({
        "account_remark": "Custom Desktop OAuth",
        "reuse_account_id": "acc-reuse-1",
        "client_id": "live-client-id.apps.googleusercontent.com",
        "client_secret": "live-client-secret",
        "redirect_uri": "http://127.0.0.1:53682/",
        "scope_mode": "readwrite",
        "custom_scopes": ["https://www.googleapis.com/auth/drive"]
    });
    let oauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/oauth/url")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(oauth_req_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oauth_resp.status(), StatusCode::OK);

    // Normal System Settings save must apply unrelated settings while preserving oauth_draft intact.
    let save_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_settings_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_resp.status(), StatusCode::OK);

    let after_settings = state.coord.db.load_config().unwrap();
    assert_eq!(after_settings.google.qps_limit, 7.5);
    assert_eq!(
        after_settings.oauth_draft.account_remark,
        "Custom Desktop OAuth"
    );
    assert_eq!(after_settings.oauth_draft.reuse_account_id, "acc-reuse-1");
    assert_eq!(
        after_settings.oauth_draft.redirect_uri,
        "http://127.0.0.1:53682/"
    );
    assert_eq!(after_settings.oauth_draft.scope_mode, "readwrite");
    assert_eq!(
        after_settings.oauth_draft.client_id,
        "live-client-id.apps.googleusercontent.com"
    );
    assert_eq!(
        after_settings.oauth_draft.client_secret,
        "live-client-secret"
    );

    // Full backup restore (?restore=true) updates non-secret oauth_draft fields while keeping redacted secrets.
    let mut restored_cfg = redact_config(after_settings.clone());
    restored_cfg.oauth_draft.account_remark = "Restored Backup Account".into();
    restored_cfg.oauth_draft.redirect_uri =
        "https://restored.example.com/api/oauth/callback".into();
    restored_cfg.oauth_draft.scope_mode = "full_admin_all".into();
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(serde_json::to_string(&restored_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);

    let after_restore = state.coord.db.load_config().unwrap();
    assert_eq!(
        after_restore.oauth_draft.account_remark,
        "Restored Backup Account"
    );
    assert_eq!(
        after_restore.oauth_draft.redirect_uri,
        "https://restored.example.com/api/oauth/callback"
    );
    assert_eq!(after_restore.oauth_draft.scope_mode, "full_admin_all");
    assert_eq!(
        after_restore.oauth_draft.client_id,
        "live-client-id.apps.googleusercontent.com"
    );
    assert_eq!(
        after_restore.oauth_draft.client_secret,
        "live-client-secret"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_brand_icon_normalization_and_auth_status_exposure() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "brand-icon-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let mut invalid_cfg = redact_config(cfg.clone());
    invalid_cfg.server.brand_icon = "unsupported-slop".into();
    let put_invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer brand-icon-token")
                .body(Body::from(serde_json::to_string(&invalid_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_invalid.status(), StatusCode::OK);
    assert_eq!(
        state.coord.db.load_config().unwrap().server.brand_icon,
        "swiss-cobalt"
    );

    let mut valid_cfg = redact_config(cfg);
    valid_cfg.server.brand_icon = "monochrome-loop".into();
    let put_valid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer brand-icon-token")
                .body(Body::from(serde_json::to_string(&valid_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_valid.status(), StatusCode::OK);
    assert_eq!(
        state.coord.db.load_config().unwrap().server.brand_icon,
        "monochrome-loop"
    );

    // Public auth status exposes chosen brand_icon even when unauthenticated.
    let status_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(status_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["brand_icon"], "monochrome-loop");

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_preserves_file_manager_roots_from_fm_api_and_restore_updates_them() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let media_tmp = tempfile::tempdir().expect("media tempdir");
    let custom_root = media_tmp.path().join("movies");
    let restored_root = media_tmp.path().join("restored");
    std::fs::create_dir_all(&custom_root).unwrap();
    std::fs::create_dir_all(&restored_root).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.logging.log_save_enabled = false;
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "fm-roots-guard-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    let mut stale_settings_cfg = redact_config(init_cfg.clone());
    stale_settings_cfg.google.qps_limit = 6.5;
    assert!(stale_settings_cfg.file_manager_roots.is_empty());

    // Add a FileManager root out of band via POST /api/fm/roots
    let add_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "path": custom_root.to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);
    let added_body = axum::body::to_bytes(add_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let added_root: FileManagerRoot = serde_json::from_slice(&added_body).unwrap();
    assert_eq!(added_root.name, "Movies");

    // Submitting a stale AppConfig snapshot must preserve the newly added root in SQLite and HTTP 200
    let save_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_settings_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_resp.status(), StatusCode::OK);
    let save_body = axum::body::to_bytes(save_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let save_cfg_resp: AppConfig = serde_json::from_slice(&save_body).unwrap();
    assert_eq!(save_cfg_resp.google.qps_limit, 6.5);
    assert_eq!(save_cfg_resp.file_manager_roots.len(), 1);
    assert_eq!(save_cfg_resp.file_manager_roots[0].id, added_root.id);

    let after_save = state.coord.db.load_config().unwrap();
    assert_eq!(after_save.file_manager_roots.len(), 1);
    assert_eq!(after_save.file_manager_roots[0].id, added_root.id);

    // Deleting the root via DELETE /api/fm/roots/:id must not be undone by a stale PUT /api/config
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/fm/roots/{}", added_root.id))
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    // Replacing the removed directory with a regular file makes it a broken root on disk;
    // a stale PUT /api/config (!restore) must skip FS validation and succeed
    std::fs::remove_dir_all(&custom_root).unwrap();
    std::fs::write(&custom_root, b"not-a-directory").unwrap();

    let mut stale_with_deleted_root = save_cfg_resp.clone();
    stale_with_deleted_root.google.qps_limit = 7.0;
    let save_after_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_with_deleted_root).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_after_del.status(), StatusCode::OK);
    let after_del_save = state.coord.db.load_config().unwrap();
    assert_eq!(after_del_save.google.qps_limit, 7.0);
    assert!(after_del_save.file_manager_roots.is_empty());

    // Restoring a missing root via ?restore=true must still validate on disk and return 400
    let broken_restore_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_with_deleted_root).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(broken_restore_resp.status(), StatusCode::BAD_REQUEST);

    // Explicit backup restore (?restore=true) still replaces file_manager_roots
    let mut restore_cfg = redact_config(after_del_save);
    restore_cfg.file_manager_roots.push(FileManagerRoot {
        id: "fmroot-restored".into(),
        name: "Restored".into(),
        path: restored_root.to_string_lossy().to_string(),
    });
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(serde_json::to_string(&restore_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    let after_restore = state.coord.db.load_config().unwrap();
    assert_eq!(after_restore.file_manager_roots.len(), 1);
    assert_eq!(after_restore.file_manager_roots[0].id, "fmroot-restored");

    state.coord.shutdown_log_writer().await;
}

#[test]
fn test_validate_app_config_checks_moviepilot_host_and_timeout_bounds() {
    let base = AppConfig::default();
    assert!(validate_app_config(&base).is_ok());

    let mut valid_cfg = base.clone();
    valid_cfg.moviepilot.host = "HTTPS://mp.example.com:3000/sub".into();
    valid_cfg.moviepilot.timeout_seconds = 1;
    assert!(validate_app_config(&valid_cfg).is_ok());

    valid_cfg.moviepilot.timeout_seconds = 15;
    assert!(validate_app_config(&valid_cfg).is_ok());

    let mut bad_scheme = base.clone();
    bad_scheme.moviepilot.host = "ftp://mp.example.com:3000".into();
    let err = validate_app_config(&bad_scheme).unwrap_err();
    assert!(err.contains("moviepilot.host"), "unexpected err: {}", err);

    let mut missing_host = base.clone();
    missing_host.moviepilot.host = "http://".into();
    let err = validate_app_config(&missing_host).unwrap_err();
    assert!(err.contains("moviepilot.host"), "unexpected err: {}", err);

    let mut zero_timeout = base.clone();
    zero_timeout.moviepilot.timeout_seconds = 0;
    let err = validate_app_config(&zero_timeout).unwrap_err();
    assert!(
        err.contains("moviepilot.timeout_seconds"),
        "unexpected err: {}",
        err
    );

    let mut high_timeout = base;
    high_timeout.moviepilot.timeout_seconds = 16;
    let err = validate_app_config(&high_timeout).unwrap_err();
    assert!(
        err.contains("moviepilot.timeout_seconds"),
        "unexpected err: {}",
        err
    );
}

#[test]
fn test_validate_app_config_rejects_empty_and_whitespace_auth_username() {
    let base = AppConfig::default();

    for enabled in [true, false] {
        for bad_username in ["", "   ", "\t\n "] {
            let mut cfg = base.clone();
            cfg.auth.enabled = enabled;
            cfg.auth.username = bad_username.to_string();
            let err = validate_app_config(&cfg).unwrap_err();
            assert!(
                err.contains("auth.username"),
                "expected auth.username error for enabled={}, username={:?}, got: {}",
                enabled,
                bad_username,
                err
            );
        }
    }

    let mut valid_cfg = base;
    valid_cfg.auth.username = "ops_admin".to_string();
    assert!(validate_app_config(&valid_cfg).is_ok());
}

#[test]
fn test_prepare_preserved_config_secrets_trims_username_before_rotation_check() {
    let mut existing = AppConfig::default();
    existing.auth.username = "admin".to_string();
    existing.auth.api_token = "tok-stable-123".to_string();

    let mut padded_same = redact_config(existing.clone());
    padded_same.auth.username = "  admin \t ".to_string();
    let merged_same = merge_preserved_config_secrets(padded_same, &existing);
    assert_eq!(merged_same.auth.username, "admin");
    assert_eq!(merged_same.auth.api_token, "tok-stable-123");

    let mut padded_renamed = redact_config(existing.clone());
    padded_renamed.auth.username = "  ops_admin  ".to_string();
    let merged_renamed = merge_preserved_config_secrets(padded_renamed, &existing);
    assert_eq!(merged_renamed.auth.username, "ops_admin");
    assert_ne!(merged_renamed.auth.api_token, "tok-stable-123");
    assert!(!merged_renamed.auth.api_token.trim().is_empty());
}

#[tokio::test]
async fn test_http_put_config_and_restore_validate_and_trim_auth_username() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = true;
    init_cfg.auth.username = "admin".to_string();
    init_cfg.auth.api_token = "tok-username-guard".to_string();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let now = Utc::now();
    state.auth_sessions.lock().insert(
        "sess-active".to_string(),
        AuthSession {
            auth_fingerprint: [0u8; 32],
            created_at: now,
            expires_at: now + chrono::Duration::hours(1),
        },
    );
    let app = build_router(state.clone());

    for uri in ["/api/config", "/api/config?restore=true"] {
        for bad_username in ["", "   "] {
            let mut bad_cfg = redact_config(init_cfg.clone());
            bad_cfg.auth.username = bad_username.to_string();
            let req = Request::builder()
                .method("PUT")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer tok-username-guard")
                .body(Body::from(serde_json::to_vec(&bad_cfg).unwrap()))
                .unwrap();
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for {} with username {:?}",
                uri,
                bad_username
            );
        }
    }

    let after_rejected = state.coord.db.load_config().unwrap();
    assert_eq!(after_rejected.auth.username, "admin");
    assert_eq!(after_rejected.auth.api_token, "tok-username-guard");
    assert!(state.auth_sessions.lock().contains_key("sess-active"));

    // Backup JSON omitting auth.username relies on serde default "admin".
    let mut backup_value = serde_json::to_value(redact_config(init_cfg.clone())).unwrap();
    backup_value["auth"]
        .as_object_mut()
        .unwrap()
        .remove("username");
    let restore_req = Request::builder()
        .method("PUT")
        .uri("/api/config?restore=true")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer tok-username-guard")
        .body(Body::from(serde_json::to_vec(&backup_value).unwrap()))
        .unwrap();
    let restore_resp = app.clone().oneshot(restore_req).await.unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    let after_restore = state.coord.db.load_config().unwrap();
    assert_eq!(after_restore.auth.username, "admin");
    assert_eq!(after_restore.auth.api_token, "tok-username-guard");

    // Whitespace padding around the existing username trims without rotating token or sessions.
    let mut padded_same = redact_config(after_restore);
    padded_same.auth.username = "  admin  ".to_string();
    let padded_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer tok-username-guard")
        .body(Body::from(serde_json::to_vec(&padded_same).unwrap()))
        .unwrap();
    let padded_resp = app.clone().oneshot(padded_req).await.unwrap();
    assert_eq!(padded_resp.status(), StatusCode::OK);
    let after_padded = state.coord.db.load_config().unwrap();
    assert_eq!(after_padded.auth.username, "admin");
    assert_eq!(after_padded.auth.api_token, "tok-username-guard");
    assert!(state.auth_sessions.lock().contains_key("sess-active"));

    // A genuine rename trims whitespace, rotates api_token, and invalidates active sessions.
    let mut renamed = redact_config(after_padded);
    renamed.auth.username = "  ops_admin  ".to_string();
    let rename_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer tok-username-guard")
        .body(Body::from(serde_json::to_vec(&renamed).unwrap()))
        .unwrap();
    let rename_resp = app.oneshot(rename_req).await.unwrap();
    assert_eq!(rename_resp.status(), StatusCode::OK);
    let after_rename = state.coord.db.load_config().unwrap();
    assert_eq!(after_rename.auth.username, "ops_admin");
    assert_ne!(after_rename.auth.api_token, "tok-username-guard");
    assert!(state.auth_sessions.lock().is_empty());

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_domain_restriction_validation_list_delay_and_legacy_ssl() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.google.list_delay_ms = 320;
    init_cfg.server.ssl_enabled = true;
    init_cfg.server.ssl_cert_path = "/legacy/cert.pem".to_string();
    init_cfg.server.ssl_key_path = "/legacy/key.pem".to_string();

    let state = build_test_api_state(tmp.path(), &init_cfg);
    // SyncCoordinator::new loads google.list_delay_ms into GoogleDriveHub at startup.
    assert_eq!(state.coord.gdrive.list_delay_ms(), 320);

    // Enabling restrict_to_domain without public_url returns 400 Bad Request.
    let mut missing_url = init_cfg.clone();
    missing_url.server.restrict_to_domain = true;
    missing_url.server.public_url = "   ".to_string();
    let err = put_config(State(state.clone()), Json(missing_url))
        .await
        .unwrap_err();
    assert_eq!(err.0, StatusCode::BAD_REQUEST);

    // Invalid public_url with restrict_to_domain enabled also returns 400.
    let mut invalid_url = init_cfg.clone();
    invalid_url.server.restrict_to_domain = true;
    invalid_url.server.public_url = "not-a-url".to_string();
    let err = put_config(State(state.clone()), Json(invalid_url))
        .await
        .unwrap_err();
    assert_eq!(err.0, StatusCode::BAD_REQUEST);

    // Valid public_url + updated list_delay_ms succeeds and updates live GoogleDriveHub delay.
    let mut valid_cfg = init_cfg.clone();
    valid_cfg.server.restrict_to_domain = true;
    valid_cfg.server.public_url = "https://panel.example.com".to_string();
    valid_cfg.google.list_delay_ms = 450;
    let Json(saved) = put_config(State(state.clone()), Json(valid_cfg))
        .await
        .unwrap();
    assert!(saved.server.restrict_to_domain);
    assert_eq!(saved.google.list_delay_ms, 450);
    assert!(saved.server.ssl_enabled);
    assert_eq!(saved.server.ssl_cert_path, "/legacy/cert.pem");
    assert_eq!(saved.server.ssl_key_path, "/legacy/key.pem");
    assert_eq!(state.coord.gdrive.list_delay_ms(), 450);

    // Legacy JSON omitting or containing ssl_* fields deserializes cleanly via #[serde(default)].
    let mut stripped = serde_json::to_value(&saved).unwrap();
    let server_obj = stripped["server"].as_object_mut().unwrap();
    server_obj.remove("ssl_enabled");
    server_obj.remove("ssl_cert_path");
    server_obj.remove("ssl_key_path");
    let parsed: AppConfig = serde_json::from_value(stripped).unwrap();
    assert!(!parsed.server.ssl_enabled);
    assert!(parsed.server.ssl_cert_path.is_empty());
    assert!(parsed.server.ssl_key_path.is_empty());

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_db_failure_isolates_live_gdrive_and_dispatcher_policies() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.google.proxy_url.clear();
    init_cfg.google.qps_limit = 4.0;
    init_cfg.google.list_delay_ms = 250;
    init_cfg.server.block_private_outbound = false;
    init_cfg.server.outbound_allowlist.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);
    let pre_proxy = state.coord.gdrive.current_proxy_url();
    let pre_qps = state.coord.gdrive.current_qps_limit();
    let pre_list_delay = state.coord.gdrive.list_delay_ms();
    let pre_gdrive_policy = state.coord.gdrive.current_outbound_policy();
    let pre_dispatcher_policy = state.coord.dispatcher.current_outbound_policy();

    // Corrupt app_kv without invalidating config_cache so load_config succeeds while update_config fails.
    state
        .coord
        .db
        .corrupt_kv_row_without_cache_for_test("config", "{not valid json")
        .unwrap();

    let mut next_cfg = redact_config(init_cfg);
    next_cfg.google.proxy_url = "http://proxy.example.com:8080".to_string();
    next_cfg.google.qps_limit = 12.0;
    next_cfg.google.list_delay_ms = 600;
    next_cfg.server.block_private_outbound = true;
    next_cfg.server.outbound_allowlist = vec!["10.0.0.0/8".to_string()];

    let err = put_config(State(state.clone()), Json(next_cfg))
        .await
        .unwrap_err();
    assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR);

    assert_eq!(state.coord.gdrive.current_proxy_url(), pre_proxy);
    assert_eq!(state.coord.gdrive.current_qps_limit(), pre_qps);
    assert_eq!(state.coord.gdrive.list_delay_ms(), pre_list_delay);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        pre_gdrive_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        pre_dispatcher_policy
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_preserves_concurrent_set_log_level_during_blocking_fs_validation() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_root");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.logging.log_level = "info".to_string();
    init_cfg.server.debounce_seconds = 5;
    init_cfg.strm_defaults.default_strm_output_root.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    // Hold all blocking_fs_semaphore permits so put_config pauses after loading its snapshot.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut put_payload = redact_config(init_cfg);
    put_payload.server.debounce_seconds = 42;
    put_payload.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_for_put = state.clone();
    let put_handle =
        tokio::spawn(async move { put_config(State(state_for_put), Json(put_payload)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        !put_handle.is_finished(),
        "put_config should wait on blocking_fs_semaphore before committing"
    );

    let log_level_req = Request::builder()
        .method("PUT")
        .uri("/api/logs/level")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "level": "debug" })).unwrap(),
        ))
        .unwrap();
    let log_level_resp = app.oneshot(log_level_req).await.unwrap();
    assert_eq!(log_level_resp.status(), StatusCode::OK);
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    drop(held_permits);
    let Json(saved_resp) = put_handle.await.unwrap().unwrap();
    assert_eq!(saved_resp.server.debounce_seconds, 42);
    assert_eq!(saved_resp.logging.log_level, "debug");

    let cached = state.coord.db.load_config().unwrap();
    assert_eq!(cached.server.debounce_seconds, 42);
    assert_eq!(cached.logging.log_level, "debug");

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert_eq!(persisted.server.debounce_seconds, 42);
    assert_eq!(persisted.logging.log_level, "debug");
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_concurrent_non_overlapping_saves_merge_and_preserve_rotated_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_merge");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.server.debounce_seconds = 5;
    init_cfg.server.fallback_poll_minutes = 15;
    init_cfg.server.block_private_outbound = false;
    init_cfg.server.outbound_allowlist.clear();
    init_cfg.google.qps_limit = 4.0;
    init_cfg.google.list_delay_ms = 250;
    init_cfg.telegram.bot_token = "old-tg-token".to_string();
    init_cfg.emby_servers = vec![EmbyServerConfig {
        id: "emby-1".to_string(),
        name: "Main Emby".to_string(),
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "old-emby-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }];

    let state = build_test_api_state(tmp.path(), &init_cfg);

    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    // Request A pauses during blocking FS validation while editing debounce, list_delay_ms, and emby_servers[0].name.
    let mut req_a_cfg = redact_config(init_cfg.clone());
    req_a_cfg.server.debounce_seconds = 19;
    req_a_cfg.google.list_delay_ms = 500;
    req_a_cfg.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();
    req_a_cfg.emby_servers[0].name = "Main Emby Renamed".to_string();

    let state_a = state.clone();
    let handle_a = tokio::spawn(async move { put_config(State(state_a), Json(req_a_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_a.is_finished());

    // Request B skips blocking FS validation and commits non-overlapping edits plus rotated secrets.
    let mut req_b_cfg = redact_config(init_cfg);
    req_b_cfg.server.fallback_poll_minutes = 45;
    req_b_cfg.server.block_private_outbound = true;
    req_b_cfg.server.outbound_allowlist = vec!["10.1.0.0/16".to_string()];
    req_b_cfg.google.qps_limit = 9.0;
    req_b_cfg.telegram.bot_token = "rotated-tg-token".to_string();
    req_b_cfg.emby_servers[0].api_key = "rotated-emby-key".to_string();

    let Json(saved_b) = put_config(State(state.clone()), Json(req_b_cfg))
        .await
        .unwrap();
    assert_eq!(saved_b.server.fallback_poll_minutes, 45);
    assert!(saved_b.server.block_private_outbound);

    drop(held_permits);
    let Json(saved_a) = handle_a.await.unwrap().unwrap();
    assert_eq!(saved_a.server.debounce_seconds, 19);
    assert_eq!(saved_a.server.fallback_poll_minutes, 45);
    assert_eq!(saved_a.google.list_delay_ms, 500);
    assert_eq!(saved_a.google.qps_limit, 9.0);
    assert!(saved_a.server.block_private_outbound);
    assert_eq!(saved_a.emby_servers[0].name, "Main Emby Renamed");

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert_eq!(persisted.server.debounce_seconds, 19);
    assert_eq!(persisted.server.fallback_poll_minutes, 45);
    assert_eq!(persisted.google.list_delay_ms, 500);
    assert_eq!(persisted.google.qps_limit, 9.0);
    assert!(persisted.server.block_private_outbound);
    assert_eq!(
        persisted.server.outbound_allowlist,
        vec!["10.1.0.0/16".to_string()]
    );
    assert_eq!(persisted.telegram.bot_token, "rotated-tg-token");
    assert_eq!(persisted.emby_servers[0].name, "Main Emby Renamed");
    assert_eq!(persisted.emby_servers[0].api_key, "rotated-emby-key");

    let expected_policy =
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.1.0.0/16".to_string()]);
    assert_eq!(state.coord.gdrive.current_qps_limit(), 9.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 500);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        expected_policy
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_commit_sequence_guard_prevents_stale_runtime_policy_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    let state = build_test_api_state(tmp.path(), &init_cfg);

    let newer_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 12.0, true, &["10.2.0.0/16".to_string()])
        .unwrap();
    let mut newer_logging = init_cfg.logging.clone();
    newer_logging.log_level = "debug".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        2,
        Some(newer_gdrive),
        700,
        true,
        &["10.2.0.0/16".to_string()],
        newer_logging,
        Err("disabled".to_string()),
    ));

    let stale_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 2.0, false, &[])
        .unwrap();
    let mut stale_logging = init_cfg.logging.clone();
    stale_logging.log_level = "warn".to_string();
    assert!(!state.coord.apply_committed_runtime_policies(
        1,
        Some(stale_gdrive),
        100,
        false,
        &[],
        stale_logging,
        Err("disabled".to_string()),
    ));

    let expected_policy =
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.2.0.0/16".to_string()]);
    assert_eq!(state.coord.gdrive.current_qps_limit(), 12.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 700);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    // A newer set_log_level commit survives an older full-config apply that has not yet run.
    assert!(state.coord.apply_committed_log_level(4, "warn".to_string()));
    assert!(!state
        .coord
        .apply_committed_log_level(3, "trace".to_string()));
    let mid_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 15.0, false, &[])
        .unwrap();
    let mut mid_logging = init_cfg.logging.clone();
    mid_logging.log_level = "info".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        3,
        Some(mid_gdrive),
        333,
        false,
        &[],
        mid_logging,
        Err("disabled".to_string()),
    ));
    assert_eq!(state.coord.gdrive.current_qps_limit(), 15.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 333);
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("warn".to_string(), "warn".to_string(), false)
    );

    // Passing None skips gdrive reconfiguration while still updating list_delay, dispatcher, and logging.
    let mut none_gdrive_logging = init_cfg.logging.clone();
    none_gdrive_logging.log_level = "error".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        5,
        None,
        444,
        true,
        &["10.3.0.0/16".to_string()],
        none_gdrive_logging,
        Err("disabled".to_string()),
    ));
    assert_eq!(state.coord.gdrive.current_qps_limit(), 15.0);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        crate::outbound::OutboundPolicy::from_config_and_env(false, &[])
    );
    assert_eq!(state.coord.gdrive.list_delay_ms(), 444);
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.3.0.0/16".to_string()])
    );
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("error".to_string(), "error".to_string(), false)
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_concurrent_merge_invalid_state_returns_400_without_persisting_or_arming_grace(
) {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_merge_invalid");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.server.public_url = "https://panel.example.com".to_string();
    init_cfg.server.restrict_to_domain = false;
    init_cfg.server.gd_webhook_path = "/gd-hook-init".to_string();
    init_cfg.server.gd_webhook_secret = "secret-init".to_string();
    init_cfg.server.block_private_outbound = false;
    init_cfg.google.proxy_url.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);

    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    // Request A enables restrict_to_domain and changes gd_webhook_path against the snapshot with public_url set.
    let mut req_a = redact_config(init_cfg.clone());
    req_a.server.restrict_to_domain = true;
    req_a.server.gd_webhook_path = "/gd-hook-a".to_string();
    req_a.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_a = state.clone();
    let handle_a = tokio::spawn(async move { put_config(State(state_a), Json(req_a)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_a.is_finished());

    // Request B clears public_url while restrict_to_domain is still false (valid on its own).
    let mut req_b = redact_config(init_cfg.clone());
    req_b.server.public_url.clear();
    let _ = put_config(State(state.clone()), Json(req_b)).await.unwrap();
    // Clear webhook grace recorded by Request B so we can assert Request A does not arm grace on rejection.
    *state.webhook_grace.lock() = WebhookGraceState::default();

    drop(held_permits);
    let err = handle_a.await.unwrap().unwrap_err();
    assert_eq!(
        err.0,
        StatusCode::BAD_REQUEST,
        "invalid merged config must return HTTP 400 instead of 500"
    );

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert!(!persisted.server.restrict_to_domain);
    assert!(persisted.server.public_url.is_empty());
    assert_eq!(persisted.server.gd_webhook_path, "/gd-hook-init");
    assert!(
        !state
            .webhook_grace
            .lock()
            .matches_grace_path("/gd-hook-init"),
        "rejected merged config must not arm webhook_grace"
    );

    // Concurrent merge of block_private_outbound=true + private proxy_url must also return HTTP 400.
    let held_permits_2 = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();
    let base_after_b = state.coord.db.load_config().unwrap();
    let mut req_proxy = redact_config(base_after_b.clone());
    req_proxy.google.proxy_url = "http://127.0.0.1:7890".to_string();
    req_proxy.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_proxy = state.clone();
    let handle_proxy =
        tokio::spawn(async move { put_config(State(state_proxy), Json(req_proxy)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_proxy.is_finished());

    let mut req_strict = redact_config(base_after_b);
    req_strict.server.block_private_outbound = true;
    let _ = put_config(State(state.clone()), Json(req_strict))
        .await
        .unwrap();

    drop(held_permits_2);
    let proxy_err = handle_proxy.await.unwrap().unwrap_err();
    assert_eq!(
        proxy_err.0,
        StatusCode::BAD_REQUEST,
        "merged private proxy under strict outbound policy must return HTTP 400"
    );
    let persisted_2 = state.coord.db.reload_config().await.unwrap();
    assert!(persisted_2.server.block_private_outbound);
    assert!(persisted_2.google.proxy_url.is_empty());

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_origin_change_preserves_explicitly_resubmitted_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.telegram.api_base_url = "https://tg-a.example.com".to_string();
    init_cfg.telegram.bot_token = "tg-secret-same".to_string();
    init_cfg.wechat.proxy_url = "https://wc-a.example.com".to_string();
    init_cfg.wechat.appsecret = "wc-appsecret-same".to_string();
    init_cfg.wechat.bot_webhook_key = "wc-botkey-same".to_string();
    init_cfg.moviepilot.host = "https://mp-a.example.com".to_string();
    init_cfg.moviepilot.api_key = "mp-key-same".to_string();
    init_cfg.update.watchtower_url = "https://wt-a.example.com".to_string();
    init_cfg.update.watchtower_token = "wt-token-same".to_string();

    let state = build_test_api_state(tmp.path(), &init_cfg);

    // Changing origin while explicitly re-submitting the same secret must preserve all five secrets.
    let mut resubmit = init_cfg.clone();
    resubmit.telegram.api_base_url = "https://tg-b.example.com".to_string();
    resubmit.wechat.proxy_url = "https://wc-b.example.com".to_string();
    resubmit.moviepilot.host = "https://mp-b.example.com".to_string();
    resubmit.update.watchtower_url = "https://wt-b.example.com".to_string();

    let _ = put_config(State(state.clone()), Json(resubmit))
        .await
        .unwrap();
    let persisted = state.coord.db.reload_config().await.unwrap();
    assert_eq!(persisted.telegram.api_base_url, "https://tg-b.example.com");
    assert_eq!(persisted.telegram.bot_token, "tg-secret-same");
    assert_eq!(persisted.wechat.proxy_url, "https://wc-b.example.com");
    assert_eq!(persisted.wechat.appsecret, "wc-appsecret-same");
    assert_eq!(persisted.wechat.bot_webhook_key, "wc-botkey-same");
    assert_eq!(persisted.moviepilot.host, "https://mp-b.example.com");
    assert_eq!(persisted.moviepilot.api_key, "mp-key-same");
    assert_eq!(persisted.update.watchtower_url, "https://wt-b.example.com");
    assert_eq!(persisted.update.watchtower_token, "wt-token-same");

    // Changing origin with redacted (blank) secrets must still clear them.
    let mut blank_origin_change = redact_config(persisted);
    blank_origin_change.telegram.api_base_url = "https://tg-c.example.com".to_string();
    blank_origin_change.wechat.proxy_url = "https://wc-c.example.com".to_string();
    blank_origin_change.moviepilot.host = "https://mp-c.example.com".to_string();
    blank_origin_change.update.watchtower_url = "https://wt-c.example.com".to_string();

    let _ = put_config(State(state.clone()), Json(blank_origin_change))
        .await
        .unwrap();
    let cleared = state.coord.db.reload_config().await.unwrap();
    assert!(cleared.telegram.bot_token.is_empty());
    assert!(cleared.wechat.appsecret.is_empty());
    assert!(cleared.wechat.bot_webhook_key.is_empty());
    assert!(cleared.moviepilot.api_key.is_empty());
    assert!(cleared.update.watchtower_token.is_empty());

    state.coord.shutdown_log_writer().await;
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

#[tokio::test]
async fn test_put_config_rejects_deleting_referenced_mount_check_and_allows_restore() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = strm_tmp.path().join("strm_mount_integrity");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = db.load_config().unwrap();
    init_cfg.mount_checks = vec![
        CloudStatusRule {
            id: "mc-bound".into(),
            name: "GD 主挂载".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: String::new(),
        },
        CloudStatusRule {
            id: "mc-unbound".into(),
            name: "备用挂载".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: String::new(),
        },
    ];
    db.save_config(&init_cfg).await.unwrap();

    let mut task_a = sample_valid_sync_task(&strm_dir);
    task_a.id = "task-bound-a".into();
    task_a.name = "电影库同步".into();
    task_a.mount_check_group_id = "mc-bound".into();
    db.upsert_task(&task_a).await.unwrap();

    let mut task_b = sample_valid_sync_task(&strm_dir);
    task_b.id = "task-bound-b".into();
    task_b.name = "剧集库同步".into();
    task_b.mount_check_group_id = "mc-bound".into();
    db.upsert_task(&task_b).await.unwrap();

    // Legacy task referencing an already-missing rule should not block unrelated updates.
    let mut legacy_task = sample_valid_sync_task(&strm_dir);
    legacy_task.id = "task-legacy-missing".into();
    legacy_task.name = "历史遗留任务".into();
    legacy_task.mount_check_group_id = "mc-deleted-long-ago".into();
    db.upsert_task(&legacy_task).await.unwrap();

    // Non-restore PUT removing a referenced rule returns 409 with bound task names.
    let mut remove_bound_cfg = redact_config(init_cfg.clone());
    remove_bound_cfg.mount_checks.retain(|r| r.id != "mc-bound");
    let conflict_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&remove_bound_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    let conflict_body = read_json_body(conflict_resp).await;
    let err_msg = conflict_body["error"].as_str().unwrap_or_default();
    assert!(
        err_msg.contains("电影库同步") && err_msg.contains("剧集库同步"),
        "expected bound task names in 409 error, got: {}",
        err_msg
    );
    assert!(
        db.load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-bound"),
        "bound mount check rule must remain persisted after 409"
    );

    // Removing an unbound rule succeeds even when a legacy task has a dangling rule ID.
    let mut remove_unbound_cfg = redact_config(init_cfg.clone());
    remove_unbound_cfg
        .mount_checks
        .retain(|r| r.id != "mc-unbound");
    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&remove_unbound_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let after_unbound = db.load_config().unwrap();
    assert_eq!(after_unbound.mount_checks.len(), 1);
    assert_eq!(after_unbound.mount_checks[0].id, "mc-bound");

    // Restore query bypasses the deletion guard so backup restoration keeps working.
    let mut restore_cfg = redact_config(after_unbound);
    restore_cfg.mount_checks.clear();
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&restore_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    assert!(db.load_config().unwrap().mount_checks.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_rechecks_live_tasks_under_writer_sem_for_mount_check_races() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_mount_race");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();
    init_cfg.mount_checks = vec![CloudStatusRule {
        id: "mc-1".into(),
        name: "主挂载".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: String::new(),
    }];

    let state = build_test_api_state(tmp.path(), &init_cfg);

    // Pause PUT /api/config in blocking FS validation while a task concurrently binds to mc-1.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut delete_mc1_cfg = redact_config(init_cfg.clone());
    delete_mc1_cfg.mount_checks.clear();
    let state_del = state.clone();
    let del_handle =
        tokio::spawn(async move { put_config(State(state_del), Json(delete_mc1_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!del_handle.is_finished());

    let mut task_t1 = sample_valid_sync_task(&strm_dir);
    task_t1.id = "task-race-1".into();
    task_t1.name = "并发绑定任务T1".into();
    task_t1.mount_check_group_id = "mc-1".into();
    state.coord.db.upsert_task(&task_t1).await.unwrap();

    drop(held_permits);
    let del_err = del_handle.await.unwrap().unwrap_err();
    assert_eq!(del_err.0, StatusCode::CONFLICT);
    let del_msg = del_err.1 .0["error"].as_str().unwrap_or_default();
    assert!(
        del_msg.contains("并发绑定任务T1"),
        "expected bound task name in 409 error, got: {}",
        del_msg
    );
    assert!(
        state
            .coord
            .db
            .load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-1"),
        "mc-1 must remain persisted after concurrent bind conflict"
    );

    // Pause PUT /api/config editing mc-1 while a concurrent commit adds mc-2 and binds T2.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut edit_mc1_cfg = redact_config(state.coord.db.load_config().unwrap());
    edit_mc1_cfg.mount_checks[0].name = "主挂载已改名".into();
    let state_edit = state.clone();
    let edit_handle =
        tokio::spawn(async move { put_config(State(state_edit), Json(edit_mc1_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!edit_handle.is_finished());

    state
        .coord
        .db
        .update_config(|live| {
            live.mount_checks.push(CloudStatusRule {
                id: "mc-2".into(),
                name: "新增挂载".into(),
                enabled: true,
                sign_file: String::new(),
                sign_file_url: String::new(),
            });
            Ok(())
        })
        .await
        .unwrap();

    let mut task_t2 = sample_valid_sync_task(&strm_dir);
    task_t2.id = "task-race-2".into();
    task_t2.name = "并发新增绑定任务T2".into();
    task_t2.mount_check_group_id = "mc-2".into();
    state.coord.db.upsert_task(&task_t2).await.unwrap();

    drop(held_permits);
    let edit_err = edit_handle.await.unwrap().unwrap_err();
    assert_eq!(edit_err.0, StatusCode::CONFLICT);
    let edit_msg = edit_err.1 .0["error"].as_str().unwrap_or_default();
    assert!(
        edit_msg.contains("并发新增绑定任务T2"),
        "expected concurrently bound task T2 in 409 error, got: {}",
        edit_msg
    );
    assert!(
        state
            .coord
            .db
            .load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-2"),
        "mc-2 must not be dropped by merge_config_diff when bound to T2"
    );

    state.coord.shutdown_log_writer().await;
}
