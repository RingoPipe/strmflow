use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;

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
        server_type: crate::models::MediaServerType::Emby,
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

    // Redact config must strip all secrets while keeping non-secret fields intact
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

    // Round-trip saving redacted config preserves every stored secret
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

    // Explicit clearing of proxy_url, optional secrets, and removing a sensitive header are respected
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

    // Proxy URL without credentials remains unchanged on redact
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
        server_type: crate::models::MediaServerType::Emby,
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

#[test]
fn test_merge_preserved_config_secrets_honors_explicit_moviepilot_clear_flag() {
    let mut existing = AppConfig::default();
    existing.moviepilot.host = "http://127.0.0.1:3000".into();
    existing.moviepilot.api_key = "INERT_MP_EXISTING_KEY".into();

    // Blank api_key with clear_api_key=false preserves existing key.
    let mut keep_req = redact_config(existing.clone());
    assert!(keep_req.moviepilot.api_key.is_empty());
    assert!(!keep_req.moviepilot.clear_api_key);
    let kept = merge_preserved_config_secrets(keep_req.clone(), &existing);
    assert_eq!(kept.moviepilot.api_key, "INERT_MP_EXISTING_KEY");
    assert!(!kept.moviepilot.clear_api_key);

    // Explicit clear_api_key=true clears the persisted key and resets the transient flag.
    keep_req.moviepilot.clear_api_key = true;
    let cleared = merge_preserved_config_secrets(keep_req, &existing);
    assert!(cleared.moviepilot.api_key.is_empty());
    assert!(!cleared.moviepilot.clear_api_key);
}
