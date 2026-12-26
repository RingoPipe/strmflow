use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::collections::HashMap;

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
        server_type: crate::models::MediaServerType::Emby,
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

    // Same normalized origin (including default port normalization and path changes) preserves secrets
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

    // Changed scheme, host, or port must NOT reuse stored secrets or sensitive headers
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

    // Explicit new secret supplied alongside origin change is kept
    let mut rotated = redact_config(stored.clone());
    rotated.moviepilot.host = "https://new-mp.local:3000".into();
    rotated.moviepilot.api_key = "NEW_MOVIEPILOT_KEY".into();
    rotated.emby_servers[0].host = "http://new-emby.local:8096".into();
    rotated.emby_servers[0].api_key = "NEW_EMBY_KEY".into();
    let merged_rotated = merge_preserved_config_secrets(rotated, &stored);
    assert_eq!(merged_rotated.moviepilot.api_key, "NEW_MOVIEPILOT_KEY");
    assert_eq!(merged_rotated.emby_servers[0].api_key, "NEW_EMBY_KEY");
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
        server_type: crate::models::MediaServerType::Emby,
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
