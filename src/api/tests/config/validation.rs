use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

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
                server_type: crate::models::MediaServerType::Emby,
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

    // Cloud metadata proxy URLs are rejected unconditionally even when block_private_outbound is false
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

    // Strict mode rejects loopback and private-IP proxy URLs unless allowlisted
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

    // Strict mode accepts explicitly allowlisted private proxy URL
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
fn test_validate_app_config_checks_health_monitor_bounds() {
    let base = AppConfig::default();
    assert!(validate_app_config(&base).is_ok());

    for bad_ratio in [-0.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut cfg = base.clone();
        cfg.health_monitor.pool_healthy_ratio_threshold = bad_ratio;
        let err = validate_app_config(&cfg).unwrap_err();
        assert!(
            err.contains("health_monitor.pool_healthy_ratio_threshold"),
            "unexpected err for ratio {:?}: {}",
            bad_ratio,
            err
        );
    }

    for bad_interval in [0, 86_401] {
        let mut cfg = base.clone();
        cfg.health_monitor.mount_probe_interval_secs = bad_interval;
        let err = validate_app_config(&cfg).unwrap_err();
        assert!(
            err.contains("health_monitor.mount_probe_interval_secs"),
            "unexpected err for interval {}: {}",
            bad_interval,
            err
        );
    }

    let mut bad_cooldown = base.clone();
    bad_cooldown.health_monitor.alert_cooldown_secs = 86_401;
    let err = validate_app_config(&bad_cooldown).unwrap_err();
    assert!(
        err.contains("health_monitor.alert_cooldown_secs"),
        "unexpected err: {}",
        err
    );

    let mut bad_warn_hours = base.clone();
    bad_warn_hours.health_monitor.watch_expiry_warn_hours = 721;
    let err = validate_app_config(&bad_warn_hours).unwrap_err();
    assert!(
        err.contains("health_monitor.watch_expiry_warn_hours"),
        "unexpected err: {}",
        err
    );

    let mut edge_valid = base;
    edge_valid.health_monitor.mount_probe_interval_secs = 86_400;
    edge_valid.health_monitor.alert_cooldown_secs = 0;
    edge_valid.health_monitor.pool_healthy_ratio_threshold = 0.0;
    edge_valid.health_monitor.watch_expiry_warn_hours = 720;
    assert!(validate_app_config(&edge_valid).is_ok());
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
