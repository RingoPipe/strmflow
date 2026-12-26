use super::redaction::{
    is_sensitive_header_name, redact_account, redact_proxy_url, redact_workflow,
    redact_workflow_node_headers,
};
use super::secrets::{
    merge_oauth_draft_secrets, merge_preserved_headers, merge_preserved_proxy_url,
    merge_preserved_workflow_node_headers, resolve_oauth_draft_secrets, telegram_origin_matches,
    wechat_origin_matches,
};
use super::validation::validate_sync_task;
use crate::api::test_support::build_test_api_state;
use crate::models::{
    AppConfig, GoogleAccount, GoogleAuthType, OAuthAppDraft, SyncTask, TaskFolderMapping,
    WorkflowDefinition, WorkflowErrorPolicy, WorkflowNode,
};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;

fn make_workflow_node(id: &str, config: serde_json::Value) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: "http_request".into(),
        label: id.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::default(),
    }
}

fn make_workflow(webhook_token: &str, nodes: Vec<WorkflowNode>) -> WorkflowDefinition {
    WorkflowDefinition {
        id: "wf-1".into(),
        name: "Test Workflow".into(),
        description: String::new(),
        enabled: true,
        webhook_token: webhook_token.into(),
        nodes,
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    }
}

fn make_account(id: &str, auth_type: GoogleAuthType, email: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: email.into(),
        auth_type,
        client_id: "acc-client-id".into(),
        client_secret: "acc-client-secret".into(),
        refresh_token: "acc-refresh-token".into(),
        sa_private_key: "-----BEGIN PRIVATE KEY-----".into(),
        sa_project_id: "proj-1".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(8.0),
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    }
}

#[test]
fn test_redact_account_clears_secrets_and_preserves_metadata() {
    let acc = make_account("acc-1", GoogleAuthType::OAuth, "alice@example.com");
    let redacted = redact_account(acc);

    assert_eq!(redacted.id, "acc-1");
    assert_eq!(redacted.sa_project_id, "proj-1");
    assert_eq!(redacted.qps_limit, Some(8.0));
    assert_ne!(redacted.email, "alice@example.com");
    assert!(redacted.email.contains("@example.com"));
    assert!(redacted.client_id.is_empty());
    assert!(redacted.client_secret.is_empty());
    assert!(redacted.refresh_token.is_empty());
    assert!(redacted.sa_private_key.is_empty());
}

#[test]
fn test_is_sensitive_header_name_matches_expected_patterns() {
    for sensitive in [
        "Authorization",
        "  proxy-authorization ",
        "Cookie",
        "Set-Cookie",
        "X-Api-Token",
        "X-Webhook-Secret",
        "X-Emby-Key",
        "X-Auth-User",
        "X-User-Password",
        "X-Passwd",
        "X-Credential-Id",
        "X-Bearer-Value",
        "X-Hub-Signature-256",
    ] {
        assert!(
            is_sensitive_header_name(sensitive),
            "expected sensitive header: {sensitive}"
        );
    }

    for benign in [
        "",
        "   ",
        "Content-Type",
        "Accept",
        "User-Agent",
        "X-Request-Id",
        "Cache-Control",
    ] {
        assert!(
            !is_sensitive_header_name(benign),
            "expected non-sensitive header: {benign}"
        );
    }
}

#[test]
fn test_redact_proxy_url_edge_cases() {
    assert_eq!(redact_proxy_url(""), "");
    assert_eq!(redact_proxy_url("   \t "), "");
    assert_eq!(
        redact_proxy_url("  http://proxy.internal:8080  "),
        "http://proxy.internal:8080"
    );
    assert_eq!(
        redact_proxy_url("http://user:pass@proxy.internal:8080"),
        "http://proxy.internal:8080"
    );
    assert_eq!(
        redact_proxy_url("http://user@proxy.internal:8080/"),
        "http://proxy.internal:8080/"
    );
    assert_eq!(
        redact_proxy_url("http://:secret@proxy.internal:8080/path?x=1#frag"),
        "http://proxy.internal:8080/path?x=1#frag"
    );
    // Malformed URLs with embedded '@' fail closed to avoid leaking credentials.
    assert_eq!(redact_proxy_url("http://user:pass@bad host:8080"), "");
    assert_eq!(redact_proxy_url("not-a-valid-url"), "not-a-valid-url");
    // Opaque cannot-be-a-base URLs containing '@' also fail closed.
    assert_eq!(redact_proxy_url("mailto:user:pass@example.com"), "");
    assert_eq!(
        redact_proxy_url("urn:example:animal:ferret:nose"),
        "urn:example:animal:ferret:nose"
    );
    assert_eq!(
        redact_proxy_url("socks5://user:secret@proxy.internal:1080"),
        "socks5://proxy.internal:1080"
    );
}

#[test]
fn test_redact_workflow_and_node_headers_edge_cases() {
    let mut wf = make_workflow(
        "wf-secret-token",
        vec![
            make_workflow_node(
                "n1",
                json!({
                    "url": "https://hooks.example.com/a",
                    "headers": {
                        "Authorization": "Bearer top-secret",
                        "X-Api-Key": 12345,
                        "Content-Type": "application/json"
                    }
                }),
            ),
            make_workflow_node("n2", json!({ "headers": ["not-an-object"] })),
            make_workflow_node("n3", json!({ "url": "https://hooks.example.com/b" })),
        ],
    );

    redact_workflow_node_headers(&mut wf);
    assert_eq!(wf.nodes[0].config["headers"]["Authorization"], json!(""));
    assert_eq!(wf.nodes[0].config["headers"]["X-Api-Key"], json!(""));
    assert_eq!(
        wf.nodes[0].config["headers"]["Content-Type"],
        json!("application/json")
    );
    assert_eq!(wf.nodes[1].config["headers"], json!(["not-an-object"]));
    assert_eq!(wf.webhook_token, "wf-secret-token");

    let fully_redacted = redact_workflow(wf);
    assert!(fully_redacted.webhook_token.is_empty());
}

#[test]
fn test_merge_preserved_headers_and_proxy_url_edge_cases() {
    let existing = HashMap::from([
        ("Authorization".to_string(), "Bearer old-token".to_string()),
        ("X-Custom-Key".to_string(), "old-key".to_string()),
        ("X-Padded-Token".to_string(), "old-padded".to_string()),
        ("X-Plain".to_string(), "old-plain".to_string()),
    ]);
    let mut incoming = HashMap::from([
        ("authorization".to_string(), "   ".to_string()),
        ("X-Custom-Key".to_string(), "new-key".to_string()),
        (" x-padded-token ".to_string(), "".to_string()),
        ("X-Missing-Token".to_string(), "".to_string()),
        ("X-Plain".to_string(), "".to_string()),
    ]);

    merge_preserved_headers(&mut incoming, &existing);
    assert_eq!(incoming["authorization"], "Bearer old-token");
    assert_eq!(incoming["X-Custom-Key"], "new-key");
    assert_eq!(incoming[" x-padded-token "], "old-padded");
    assert_eq!(incoming["X-Missing-Token"], "");
    assert_eq!(incoming["X-Plain"], "");

    let stored_proxy = "http://user:pass@proxy.example.com:8080";
    assert_eq!(merge_preserved_proxy_url("   ", stored_proxy), "");
    assert_eq!(
        merge_preserved_proxy_url("http://proxy.example.com:8080", stored_proxy),
        stored_proxy
    );
    assert_eq!(
        merge_preserved_proxy_url("http://other.example.com:8080", stored_proxy),
        "http://other.example.com:8080"
    );
    assert_eq!(
        merge_preserved_proxy_url("http://proxy.example.com:8080", "   "),
        "http://proxy.example.com:8080"
    );
}

#[test]
fn test_wechat_and_telegram_origin_matches_defaults() {
    assert!(wechat_origin_matches("", "https://qyapi.weixin.qq.com"));
    assert!(wechat_origin_matches(
        "   ",
        "https://qyapi.weixin.qq.com/cgi-bin"
    ));
    assert!(!wechat_origin_matches("", "https://proxy.example.com"));

    assert!(telegram_origin_matches("", "https://api.telegram.org"));
    assert!(telegram_origin_matches(
        "   ",
        "https://api.telegram.org/bot123"
    ));
    assert!(!telegram_origin_matches("", "http://api.telegram.org"));
    assert!(!telegram_origin_matches(
        "https://bot.a.test",
        "https://bot.b.test"
    ));
}

#[test]
fn test_merge_preserved_workflow_node_headers_origin_and_shape_guards() {
    let existing = make_workflow(
        "tok",
        vec![
            make_workflow_node(
                "same-origin",
                json!({
                    "url": "https://api.example.com/v1/hook",
                    "headers": {
                        "Authorization": "Bearer saved",
                        "X-Secret": "s3cr3t",
                        "X-Note": "keep-me"
                    }
                }),
            ),
            make_workflow_node(
                "changed-origin",
                json!({
                    "url": "https://api.example.com/v1/hook",
                    "headers": { "Authorization": "Bearer saved" }
                }),
            ),
            make_workflow_node(
                "missing-url",
                json!({
                    "headers": { "Authorization": "Bearer saved" }
                }),
            ),
            make_workflow_node(
                "no-prev-headers",
                json!({ "url": "https://api.example.com/v1/hook" }),
            ),
        ],
    );

    let mut incoming = make_workflow(
        "",
        vec![
            make_workflow_node(
                "same-origin",
                json!({
                    "url": "https://api.example.com/v2/other",
                    "headers": {
                        "authorization": "  ",
                        "X-Secret": "override",
                        "X-Note": ""
                    }
                }),
            ),
            make_workflow_node(
                "changed-origin",
                json!({
                    "url": "https://evil.example.net/hook",
                    "headers": { "Authorization": "" }
                }),
            ),
            make_workflow_node(
                "missing-url",
                json!({
                    "url": "https://api.example.com/v1/hook",
                    "headers": { "Authorization": "" }
                }),
            ),
            make_workflow_node(
                "no-prev-headers",
                json!({
                    "url": "https://api.example.com/v1/hook",
                    "headers": { "Authorization": "" }
                }),
            ),
            make_workflow_node(
                "unknown-node",
                json!({
                    "url": "https://api.example.com/v1/hook",
                    "headers": { "Authorization": "" }
                }),
            ),
        ],
    );

    merge_preserved_workflow_node_headers(&mut incoming, &existing);

    assert_eq!(
        incoming.nodes[0].config["headers"]["authorization"],
        json!("Bearer saved")
    );
    assert_eq!(
        incoming.nodes[0].config["headers"]["X-Secret"],
        json!("override")
    );
    assert_eq!(incoming.nodes[0].config["headers"]["X-Note"], json!(""));
    assert_eq!(
        incoming.nodes[1].config["headers"]["Authorization"],
        json!("")
    );
    assert_eq!(
        incoming.nodes[2].config["headers"]["Authorization"],
        json!("")
    );
    assert_eq!(
        incoming.nodes[3].config["headers"]["Authorization"],
        json!("")
    );
    assert_eq!(
        incoming.nodes[4].config["headers"]["Authorization"],
        json!("")
    );
}

#[tokio::test]
async fn test_resolve_oauth_draft_secrets_precedence_and_sa_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &AppConfig::default());

    let oauth_target = make_account("acc-target", GoogleAuthType::OAuth, "target@example.com");
    let mut oauth_reuse = make_account("acc-reuse", GoogleAuthType::OAuth, "reuse@example.com");
    oauth_reuse.client_id = "reuse-cid".into();
    oauth_reuse.client_secret = "reuse-csec".into();
    let sa_acc = make_account(
        "acc-sa",
        GoogleAuthType::ServiceAccount,
        "sa@proj.iam.gserviceaccount.com",
    );

    state.coord.db.upsert_account(&oauth_target).await.unwrap();
    state.coord.db.upsert_account(&oauth_reuse).await.unwrap();
    state.coord.db.upsert_account(&sa_acc).await.unwrap();

    let existing = OAuthAppDraft {
        client_id: "existing-cid".into(),
        client_secret: "existing-csec".into(),
        ..Default::default()
    };

    // target_account_id takes precedence over reuse_account_id and fills login_hint.
    let resolved_target = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: " acc-target ".into(),
            reuse_account_id: "acc-reuse".into(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_target.client_id, "acc-client-id");
    assert_eq!(resolved_target.client_secret, "acc-client-secret");
    assert_eq!(resolved_target.login_hint, "target@example.com");

    // reuse_account_id fills client_id/secret without overriding login_hint.
    let resolved_reuse = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            reuse_account_id: "acc-reuse".into(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_reuse.client_id, "reuse-cid");
    assert_eq!(resolved_reuse.client_secret, "reuse-csec");
    assert!(resolved_reuse.login_hint.is_empty());

    // ServiceAccount source is ignored and falls back to existing draft secrets.
    let resolved_sa = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: "acc-sa".into(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_sa.client_id, "existing-cid");
    assert_eq!(resolved_sa.client_secret, "existing-csec");
    assert!(resolved_sa.login_hint.is_empty());

    // merge_oauth_draft_secrets preserves non-blank incoming values.
    let merged = merge_oauth_draft_secrets(
        OAuthAppDraft {
            client_id: "new-cid".into(),
            client_secret: "   ".into(),
            ..Default::default()
        },
        &existing,
    );
    assert_eq!(merged.client_id, "new-cid");
    assert_eq!(merged.client_secret, "existing-csec");
}

#[test]
fn test_validate_sync_task_numeric_and_path_boundaries() {
    let valid_base = || SyncTask {
        strm_output_dir: "/tmp/strm".into(),
        max_delete_ratio: 1.0,
        max_delete_count: 1_000_000,
        num_threads: 512,
        meta_download_cap: 512,
        meta_upload_streams: 512,
        meta_upload_cap: 512,
        poll_interval_seconds: 2_592_000,
        full_sync_interval_hours: 8_760,
        min_video_size_mb: 1_048_576,
        ..Default::default()
    };

    assert!(validate_sync_task(&valid_base()).is_ok());

    let mut ratio_zero = valid_base();
    ratio_zero.max_delete_ratio = 0.0;
    assert!(validate_sync_task(&ratio_zero).is_ok());

    for bad_ratio in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.001, 1.001] {
        let mut t = valid_base();
        t.max_delete_ratio = bad_ratio;
        assert!(validate_sync_task(&t).is_err());
    }

    type TaskMutator = fn(&mut SyncTask);
    let cases: Vec<(&str, TaskMutator)> = vec![
        ("max_delete_count", |t| t.max_delete_count = 1_000_001),
        ("num_threads", |t| t.num_threads = 513),
        ("meta_download_cap", |t| t.meta_download_cap = 513),
        ("meta_upload_streams", |t| t.meta_upload_streams = 513),
        ("meta_upload_cap", |t| t.meta_upload_cap = 513),
        ("poll_interval_seconds", |t| {
            t.poll_interval_seconds = 2_592_001
        }),
        ("full_sync_interval_hours", |t| {
            t.full_sync_interval_hours = 8_761
        }),
        ("min_video_size_mb", |t| t.min_video_size_mb = 1_048_577),
        ("max_meta_size_mb", |t| t.max_meta_size_mb = 1_048_577),
        ("empty strm_output_dir", |t| {
            t.strm_output_dir = "   ".into()
        }),
        ("traversal strm_output_dir", |t| {
            t.strm_output_dir = "/tmp/../etc".into()
        }),
        ("traversal local_mount_root", |t| {
            t.local_mount_root = "/mnt/../etc".into()
        }),
        ("traversal cloud_monitor_path", |t| {
            t.cloud_monitor_path = "/media/../root".into()
        }),
        ("traversal strm_strip_prefix", |t| {
            t.strm_strip_prefix = "/media/../secret".into()
        }),
        ("invalid cloud_base_url", |t| {
            t.cloud_base_url = "smb://nas.local/media\r\ninjected".into()
        }),
        ("invalid cloud_url_suffix", |t| {
            t.cloud_url_suffix = "/d\r\nhttp://evil.example/x.mkv".into()
        }),
        ("traversal folder_mappings.cloud_path", |t| {
            t.folder_mappings = vec![TaskFolderMapping {
                cloud_path: "/Movies/../Secret".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: String::new(),
                local_mount_path: String::new(),
            }];
        }),
        ("traversal folder_mappings.strm_sub_dir", |t| {
            t.folder_mappings = vec![TaskFolderMapping {
                cloud_path: "/Movies".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "../escape".into(),
                local_mount_path: String::new(),
            }];
        }),
        ("traversal folder_mappings.local_mount_path", |t| {
            t.folder_mappings = vec![TaskFolderMapping {
                cloud_path: "/Movies".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "Movies".into(),
                local_mount_path: "/mnt/../escape".into(),
            }];
        }),
    ];

    for (label, mutate) in cases {
        let mut t = valid_base();
        mutate(&mut t);
        assert!(
            validate_sync_task(&t).is_err(),
            "expected validate_sync_task to reject {label}"
        );
    }
}

#[tokio::test]
async fn test_config_http_routes_redaction_and_malformed_json_rejection() {
    use crate::api::build_router;
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "cfg-edge-token".into();
    cfg.google.proxy_url = "http://alice:supersecret@proxy.example.com:8080".into();
    cfg.wechat.proxy_url = "https://wcuser:wcsecret@wc.example.com:8443".into();
    cfg.telegram.api_base_url = "https://tguser:tgsecret@tg.example.com".into();
    cfg.telegram.bot_token = "123456:telegram-secret".into();
    cfg.update.watchtower_token = "wt-secret-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let get_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer cfg-edge-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);
    assert_eq!(
        get_resp
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let body = to_bytes(get_resp.into_body(), usize::MAX).await.unwrap();
    let body_text = String::from_utf8_lossy(&body);
    assert!(!body_text.contains("supersecret"));
    assert!(!body_text.contains("wcsecret"));
    assert!(!body_text.contains("tgsecret"));
    assert!(!body_text.contains("telegram-secret"));
    assert!(!body_text.contains("wt-secret-token"));
    let parsed: AppConfig = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed.google.proxy_url, "http://proxy.example.com:8080");
    assert_eq!(parsed.wechat.proxy_url, "https://wc.example.com:8443");
    assert_eq!(parsed.telegram.api_base_url, "https://tg.example.com");
    assert!(parsed.auth.api_token.is_empty());
    assert!(parsed.telegram.bot_token.is_empty());
    assert!(parsed.update.watchtower_token.is_empty());

    // Excess folder_mappings count is rejected by validate_sync_task.
    let mut too_many_mappings = SyncTask {
        strm_output_dir: "/tmp/strm".into(),
        ..Default::default()
    };
    too_many_mappings.folder_mappings = (0..257)
        .map(|idx| TaskFolderMapping {
            cloud_path: format!("/dir-{idx}"),
            cloud_folder_id: String::new(),
            strm_sub_dir: format!("dir-{idx}"),
            local_mount_path: String::new(),
        })
        .collect();
    assert!(validate_sync_task(&too_many_mappings).is_err());

    // Malformed JSON payload on PUT /api/config must fail with 400.
    let bad_put = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer cfg-edge-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{invalid-json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_put.status(), StatusCode::BAD_REQUEST);

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_config_get_put_and_restore_round_trip_preserves_and_clears_proxy_credentials() {
    use crate::api::build_router;
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "cfg-roundtrip-token".into();
    cfg.google.proxy_url = "http://alice:supersecret@proxy.example.com:8080".into();
    cfg.telegram.api_base_url = "https://tguser:tgsecret@tg.example.com".into();
    cfg.telegram.bot_token = "123456:telegram-secret".into();
    cfg.wechat.proxy_url = "https://wcuser:wcsecret@wc.example.com:8443".into();
    cfg.wechat.appsecret = "wc-appsecret".into();
    cfg.wechat.bot_webhook_key = "wc-botkey".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let get_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer cfg-roundtrip-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);
    let body = to_bytes(get_resp.into_body(), usize::MAX).await.unwrap();
    let mut redacted: AppConfig = serde_json::from_slice(&body).unwrap();
    assert_eq!(redacted.google.proxy_url, "http://proxy.example.com:8080");
    assert_eq!(redacted.telegram.api_base_url, "https://tg.example.com");
    assert_eq!(redacted.wechat.proxy_url, "https://wc.example.com:8443");

    // Standard UI GET -> PUT with an unrelated edit must preserve embedded proxy credentials.
    redacted.server.debounce_seconds = 15;
    let put_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer cfg-roundtrip-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&redacted).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let saved = state.coord.db.load_config().unwrap();
    assert_eq!(saved.server.debounce_seconds, 15);
    assert_eq!(
        saved.google.proxy_url,
        "http://alice:supersecret@proxy.example.com:8080"
    );
    assert_eq!(
        saved.telegram.api_base_url,
        "https://tguser:tgsecret@tg.example.com"
    );
    assert_eq!(saved.telegram.bot_token, "123456:telegram-secret");
    assert_eq!(
        saved.wechat.proxy_url,
        "https://wcuser:wcsecret@wc.example.com:8443"
    );
    assert_eq!(saved.wechat.appsecret, "wc-appsecret");
    assert_eq!(saved.wechat.bot_webhook_key, "wc-botkey");

    // PUT /api/config?restore=true with redacted URLs must also preserve embedded credentials.
    let restore_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::AUTHORIZATION, "Bearer cfg-roundtrip-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&redacted).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    let restored = state.coord.db.load_config().unwrap();
    assert_eq!(
        restored.google.proxy_url,
        "http://alice:supersecret@proxy.example.com:8080"
    );
    assert_eq!(
        restored.telegram.api_base_url,
        "https://tguser:tgsecret@tg.example.com"
    );
    assert_eq!(
        restored.wechat.proxy_url,
        "https://wcuser:wcsecret@wc.example.com:8443"
    );

    // Explicitly clearing proxy URLs on PUT /api/config must wipe the stored values.
    let mut cleared_req = redacted.clone();
    cleared_req.google.proxy_url.clear();
    cleared_req.telegram.api_base_url.clear();
    cleared_req.wechat.proxy_url.clear();
    let clear_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer cfg-roundtrip-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&cleared_req).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(clear_resp.status(), StatusCode::OK);
    let cleared = state.coord.db.load_config().unwrap();
    assert!(cleared.google.proxy_url.is_empty());
    assert!(cleared.telegram.api_base_url.is_empty());
    assert!(cleared.wechat.proxy_url.is_empty());

    // Re-seed embedded credentials and verify ?restore=true with empty strings also clears them.
    let mut reseed = cleared.clone();
    reseed.google.proxy_url = "http://alice:supersecret@proxy.example.com:8080".into();
    reseed.telegram.api_base_url = "https://tguser:tgsecret@tg.example.com".into();
    reseed.wechat.proxy_url = "https://wcuser:wcsecret@wc.example.com:8443".into();
    state.coord.db.save_config(&reseed).await.unwrap();

    let restore_clear_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::AUTHORIZATION, "Bearer cfg-roundtrip-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&cleared_req).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_clear_resp.status(), StatusCode::OK);
    let restore_cleared = state.coord.db.load_config().unwrap();
    assert!(restore_cleared.google.proxy_url.is_empty());
    assert!(restore_cleared.telegram.api_base_url.is_empty());
    assert!(restore_cleared.wechat.proxy_url.is_empty());

    state.coord.shutdown_log_writer().await;
}
