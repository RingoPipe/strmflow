use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn test_custom_oauth_scopes_and_inplace_reauth_preserves_identity() {
    // 1. Composable scope resolution deduplicates and appends userinfo.email
    let resolved = GoogleDriveHub::resolve_oauth_scopes(
        "readonly",
        &[
            "https://www.googleapis.com/auth/drive".to_string(),
            "https://www.googleapis.com/auth/drive".to_string(),
        ],
    );
    assert_eq!(
        resolved,
        "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
    );
    assert!(!resolved.contains("cloud-platform"));

    // 2. URL includes custom scope + login_hint
    let url = GoogleDriveHub::build_oauth_authorize_url_with_options(
        "cid-1",
        "https://strmflow.example.com/api/oauth/callback",
        "readonly",
        &[
            "https://www.googleapis.com/auth/drive.readonly".to_string(),
            "https://www.googleapis.com/auth/cloud-platform".to_string(),
        ],
        "admin@example.com",
        "st-xyz",
    )
    .unwrap();
    let parsed = url::Url::parse(&url).unwrap();
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
    assert_eq!(
        params.get("login_hint").map(String::as_str),
        Some("admin@example.com")
    );
    let scope_q = params.get("scope").unwrap();
    assert!(scope_q.contains("drive.readonly"));
    assert!(scope_q.contains("cloud-platform"));
    assert!(scope_q.contains("userinfo.email"));

    // 3. In-place re-auth preserves account ID, QPS, enabled, created_at while updating token/scopes
    let orig_created = Utc::now() - chrono::Duration::days(10);
    let orig = GoogleAccount {
        id: "acc-keep-id".into(),
        name: "Admin".into(),
        email: "admin@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid-1".into(),
        client_secret: "sec-1".into(),
        refresh_token: "old-refresh".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes:
            "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform"
                .into(),
        qps_limit: Some(8.0),
        enabled: true,
        read_only_lock: false,
        created_at: orig_created,
    };
    let draft = OAuthAppDraft {
        account_remark: "Admin 只读".into(),
        target_account_id: "acc-keep-id".into(),
        client_id: "cid-1".into(),
        client_secret: "sec-1".into(),
        redirect_uri: "https://strmflow.example.com/api/oauth/callback".into(),
        scope_mode: "readonly".into(),
        custom_scopes: vec!["https://www.googleapis.com/auth/drive.readonly".into()],
        ..Default::default()
    };
    let updated = apply_oauth_exchange_to_account(
        Some(orig),
        &draft,
        "new-refresh".into(),
        "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email".into(),
    );
    assert_eq!(updated.id, "acc-keep-id");
    assert_eq!(updated.name, "Admin 只读");
    assert_eq!(updated.refresh_token, "new-refresh");
    assert_eq!(updated.qps_limit, Some(8.0));
    assert_eq!(updated.created_at, orig_created);
    assert!(updated.read_only_lock);
    assert!(!updated.oauth_scopes.contains("cloud-platform"));
}

#[test]
fn test_escape_html_encodes_special_characters() {
    assert_eq!(escape_html(""), "");
    assert_eq!(escape_html("plain text 123"), "plain text 123");
    assert_eq!(escape_html("&<>\"'"), "&amp;&lt;&gt;&quot;&#x27;");
    assert_eq!(
        escape_html(r#"<b data-marker="inert">probe</b>"#),
        "&lt;b data-marker=&quot;inert&quot;&gt;probe&lt;/b&gt;"
    );
    assert_eq!(
        escape_html("<script>alert('xss' & \"1\")</script>"),
        "&lt;script&gt;alert(&#x27;xss&#x27; &amp; &quot;1&quot;)&lt;/script&gt;"
    );
}

#[test]
fn test_render_oauth_success_html_escapes_fields_and_uses_meta_refresh() {
    let html = render_oauth_success_html(
        false,
        r#"Alice <img src=x onerror="alert(1)">"#,
        "alice&bob@example.com'<>",
    );
    assert!(html.contains(r#"<meta http-equiv="refresh" content="2;url=/">"#));
    assert!(!html.contains("<script"));
    assert!(html.contains("Alice &lt;img src=x onerror=&quot;alert(1)&quot;&gt;"));
    assert!(html.contains("alice&amp;bob@example.com&#x27;&lt;&gt;"));
    assert!(!html.contains(r#"<img src=x onerror="alert(1)">"#));
    assert!(html.contains(">Google 在线授权成功</h2>"));
    assert!(!html.contains("🎉"));
    assert!(!html.contains('！'));

    let reauth_html = render_oauth_success_html(true, "Alice", "alice@example.com");
    assert!(reauth_html.contains(r#"<meta http-equiv="refresh" content="2;url=/">"#));
    assert!(reauth_html.contains(">Google 重新授权成功</h2>"));
    assert!(!reauth_html.contains("🎉"));
    assert!(!reauth_html.contains('！'));
}

#[test]
fn test_oauth_callback_html_response_preserves_status_and_security_headers() {
    let resp = oauth_callback_html_response(
        StatusCode::BAD_REQUEST,
        "<html><body>bad request</body></html>",
    );
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        resp.headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
}

#[tokio::test]
async fn test_oauth_callback_escapes_error_and_sets_security_headers() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_test_api_state(tmp.path(), &AppConfig::default());
    let app = build_router(state.clone());

    // 1. Reflected error query parameter must be HTML-escaped with CSP and nosniff headers
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?error=%3Cb%20data-marker%3D%22inert%22%3Eprobe%3C%2Fb%3E")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        resp.headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let body = String::from_utf8(
        axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(
        body.contains("&lt;b data-marker=&quot;inert&quot;&gt;probe&lt;/b&gt;"),
        "expected escaped markup in response body, got: {}",
        body
    );
    assert!(
        !body.contains(r#"<b data-marker="inert">probe</b>"#),
        "raw HTML markup must not appear in response body"
    );
    assert!(body.contains("<h2>Google 授权被拒绝: "));
    assert!(!body.contains('❌'));

    // 2. Missing code branch must return 400 BAD_REQUEST with CSP and nosniff headers
    let missing_code_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_code_resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        missing_code_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        missing_code_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let missing_code_body = String::from_utf8(
        axum::body::to_bytes(missing_code_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(missing_code_body.contains("<h2>缺少授权码 code 参数</h2>"));
    assert!(!missing_code_body.contains('❌'));

    // 3. Missing state branch must return 400 BAD_REQUEST with CSP and nosniff headers
    let missing_state_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?code=test-code")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_state_resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        missing_state_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        missing_state_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let missing_state_body = String::from_utf8(
        axum::body::to_bytes(missing_state_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(missing_state_body.contains("<h2>无效或缺少 OAuth state 参数</h2>"));
    assert!(!missing_state_body.contains('❌'));

    // 4. Unknown/invalid state branch must return 400 BAD_REQUEST with CSP and nosniff headers
    let invalid_state_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?code=test-code&state=nonexistent-state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_state_resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        invalid_state_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        invalid_state_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let invalid_state_body = String::from_utf8(
        axum::body::to_bytes(invalid_state_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(invalid_state_body.contains("<h2>OAuth 授权状态无效、已过期或已被使用</h2>"));
    assert!(!invalid_state_body.contains('❌'));

    // 5. Token exchange error branch (valid state with missing OAuth draft credentials) must carry security headers
    state.oauth_states.lock().insert(
        "valid-missing-creds-state".to_string(),
        PendingOAuthState {
            draft: OAuthAppDraft::default(),
            created_at: Utc::now(),
        },
    );
    let exchange_err_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?code=test-code&state=valid-missing-creds-state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exchange_err_resp.status(), StatusCode::OK);
    assert_eq!(
        exchange_err_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        exchange_err_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let exchange_err_body = String::from_utf8(
        axum::body::to_bytes(exchange_err_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(exchange_err_body.contains("<h2>OAuth 令牌交换失败</h2>"));
    assert!(!exchange_err_body.contains('❌'));
}

async fn send_oauth_callback_request(state: ApiState, uri: &str) -> StatusCode {
    let mut app = build_router(state);
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .expect("build oauth callback request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("oauth callback router call");
    resp.status()
}

async fn send_generate_oauth_url_request(
    state: ApiState,
    api_token: &str,
    draft: &OAuthAppDraft,
) -> (StatusCode, serde_json::Value) {
    let mut app = build_router(state);
    let req = Request::builder()
        .method("POST")
        .uri("/api/oauth/url")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(serde_json::to_string(draft).unwrap()))
        .expect("build oauth url request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("oauth url router call");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .expect("read oauth url response body");
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).expect("parse oauth url response json");
    (status, json)
}

fn sample_inert_oauth_draft() -> OAuthAppDraft {
    OAuthAppDraft {
        account_remark: "Inert Test Account".into(),
        client_id: "inert-client-id.apps.googleusercontent.com".into(),
        client_secret: "inert-client-secret".into(),
        redirect_uri: "http://127.0.0.1:8686/api/oauth/callback".into(),
        scope_mode: "readonly".into(),
        ..Default::default()
    }
}

#[test]
fn test_pending_oauth_state_expiry_boundary() {
    let created_at = Utc::now();
    let entry = PendingOAuthState {
        draft: sample_inert_oauth_draft(),
        created_at,
    };
    assert!(!entry.is_expired(created_at));
    assert!(!entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS - 1)));
    assert!(entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)));
    assert!(entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 1)));
}

#[tokio::test]
async fn test_oauth_callback_rejects_missing_unknown_and_replayed_states_without_token_exchange() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Spawn a local TCP listener acting as the configured HTTP proxy so we can assert
    // whether finish_oauth_exchange attempted an outbound CONNECT to oauth2.googleapis.com.
    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock proxy");
    let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
    let proxy_hits = Arc::new(AtomicUsize::new(0));
    let proxy_hits_bg = proxy_hits.clone();
    let proxy_task = tokio::spawn(async move {
        while let Ok((stream, _)) = proxy_listener.accept().await {
            proxy_hits_bg.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.google.proxy_url = format!("http://{}", proxy_addr);
    cfg.oauth_draft = sample_inert_oauth_draft();
    let state = build_test_api_state(tmp.path(), &cfg);

    // 1. Missing state parameter must return 400 and never call finish_oauth_exchange
    assert_eq!(
        send_oauth_callback_request(state.clone(), "/api/oauth/callback?code=inert_test_code")
            .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

    // 2. Empty and whitespace-only state parameters must return 400 without outbound exchange
    assert_eq!(
        send_oauth_callback_request(
            state.clone(),
            "/api/oauth/callback?code=inert_test_code&state="
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send_oauth_callback_request(
            state.clone(),
            "/api/oauth/callback?code=inert_test_code&state=%20%20"
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

    // 3. Unknown state parameter must return 400 and NOT fall back to persisted cfg.oauth_draft
    assert_eq!(
        send_oauth_callback_request(
            state.clone(),
            "/api/oauth/callback?code=inert_test_code&state=nonexistent_state_marker"
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

    // 4. Generate a legitimate state via authenticated POST /api/oauth/url
    let (gen_status, gen_body) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &sample_inert_oauth_draft(),
    )
    .await;
    assert_eq!(gen_status, StatusCode::OK);
    let valid_state = gen_body["state"]
        .as_str()
        .expect("state token returned")
        .to_string();
    assert!(!valid_state.is_empty());

    // 5. First callback with valid state proceeds to finish_oauth_exchange (hits local proxy once)
    let valid_uri = format!(
        "/api/oauth/callback?code=inert_test_code&state={}",
        valid_state
    );
    let first_status = send_oauth_callback_request(state.clone(), &valid_uri).await;
    assert_eq!(first_status, StatusCode::OK);
    assert_eq!(
        proxy_hits.load(Ordering::SeqCst),
        1,
        "valid single-use state should proceed to token exchange"
    );

    // 6. Replaying the same state must return 400 and NOT trigger another token exchange
    assert_eq!(
        send_oauth_callback_request(state.clone(), &valid_uri).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        proxy_hits.load(Ordering::SeqCst),
        1,
        "replayed state must not trigger outbound token exchange"
    );

    proxy_task.abort();
}

#[tokio::test]
async fn test_oauth_callback_rejects_expired_state_and_generate_prunes_stale_entries() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock proxy");
    let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
    let proxy_hits = Arc::new(AtomicUsize::new(0));
    let proxy_hits_bg = proxy_hits.clone();
    let proxy_task = tokio::spawn(async move {
        while let Ok((stream, _)) = proxy_listener.accept().await {
            proxy_hits_bg.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.google.proxy_url = format!("http://{}", proxy_addr);
    cfg.oauth_draft = sample_inert_oauth_draft();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Insert an already-expired state and verify callback rejects it without hitting proxy
    let expired_state_for_callback = "expired_callback_state".to_string();
    let expired_ts = Utc::now() - chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 5);
    state.oauth_states.lock().insert(
        expired_state_for_callback.clone(),
        PendingOAuthState {
            draft: sample_inert_oauth_draft(),
            created_at: expired_ts,
        },
    );

    let expired_uri = format!(
        "/api/oauth/callback?code=inert_test_code&state={}",
        expired_state_for_callback
    );
    assert_eq!(
        send_oauth_callback_request(state.clone(), &expired_uri).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        proxy_hits.load(Ordering::SeqCst),
        0,
        "expired state must not trigger outbound token exchange"
    );
    assert!(
        !state
            .oauth_states
            .lock()
            .contains_key(&expired_state_for_callback),
        "expired state should be evicted on callback"
    );

    // Insert another expired state and verify generate_oauth_url prunes it before inserting
    let expired_state_for_prune = "expired_prune_state".to_string();
    state.oauth_states.lock().insert(
        expired_state_for_prune.clone(),
        PendingOAuthState {
            draft: sample_inert_oauth_draft(),
            created_at: expired_ts,
        },
    );

    let (gen_status, gen_body) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &sample_inert_oauth_draft(),
    )
    .await;
    assert_eq!(gen_status, StatusCode::OK);
    let fresh_state = gen_body["state"].as_str().unwrap().to_string();

    let states = state.oauth_states.lock();
    assert!(
        !states.contains_key(&expired_state_for_prune),
        "generate_oauth_url should prune expired states"
    );
    assert!(
        states.contains_key(&fresh_state),
        "generate_oauth_url should retain the newly created state"
    );
    assert_eq!(states.len(), 1);

    proxy_task.abort();
}

#[test]
fn test_oauth_states_ttl_and_capacity_eviction() {
    let mut states: HashMap<String, PendingOAuthState> = HashMap::new();
    let base = Utc::now();
    let draft = sample_inert_oauth_draft();

    // Insert MAX_OAUTH_STATES + 5 entries with strictly increasing timestamps
    for i in 0..(MAX_OAUTH_STATES + 5) {
        let ts = base + chrono::Duration::seconds(i as i64);
        insert_oauth_state(&mut states, format!("state-{:03}", i), draft.clone(), ts);
    }

    assert_eq!(states.len(), MAX_OAUTH_STATES);
    for i in 0..5 {
        assert!(
            !states.contains_key(&format!("state-{:03}", i)),
            "oldest entry state-{:03} should have been evicted",
            i
        );
    }
    for i in 5..(MAX_OAUTH_STATES + 5) {
        assert!(
            states.contains_key(&format!("state-{:03}", i)),
            "newer entry state-{:03} should be retained",
            i
        );
    }

    // Advance past TTL for older entries and verify prune_oauth_states evicts them
    let lookup_time = base + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 10);
    prune_oauth_states(&mut states, lookup_time, MAX_OAUTH_STATES);
    for i in 5..=10 {
        assert!(
            !states.contains_key(&format!("state-{:03}", i)),
            "expired entry state-{:03} should be pruned",
            i
        );
    }
    assert!(states.contains_key(&format!("state-{:03}", MAX_OAUTH_STATES + 4)));
}

#[tokio::test]
async fn test_exchange_oauth_code_manual_removes_state_entry_and_handles_raw_code() {
    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock proxy");
    let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
    let proxy_task = tokio::spawn(async move {
        while let Ok((stream, _)) = proxy_listener.accept().await {
            drop(stream);
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.google.proxy_url = format!("http://{}", proxy_addr);
    cfg.oauth_draft = sample_inert_oauth_draft();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Generate a pending state via POST /api/oauth/url
    let (gen_status, gen_body) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &sample_inert_oauth_draft(),
    )
    .await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();
    assert!(state.oauth_states.lock().contains_key(&state_token));

    // Call POST /api/oauth/exchange with callback URL containing code & state
    let mut app = build_router(state.clone());
    let exchange_body = json!({
        "code_or_url": format!(
            "http://127.0.0.1:8686/api/oauth/callback?code=manual_code_123&state={}",
            state_token
        )
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/oauth/exchange")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer test-admin-token")
        .body(Body::from(exchange_body.to_string()))
        .expect("build manual exchange request");
    let _resp = tower::Service::call(&mut app, req)
        .await
        .expect("manual exchange router call");

    assert!(
        !state.oauth_states.lock().contains_key(&state_token),
        "manual exchange with callback URL must remove state from oauth_states"
    );

    // Verify raw code parser returns None for state
    let (code, parsed_state) =
        parse_manual_oauth_code_and_state("4/0Araw-auth-code").expect("parse raw code");
    assert_eq!(code, "4/0Araw-auth-code");
    assert!(parsed_state.is_none());

    proxy_task.abort();
}

#[tokio::test]
async fn test_dynamic_oauth_callback_routes_custom_api_and_non_api_paths() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.server.oauth_redirect_uri = "https://gdw.example.com/api/auth/callback".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    // Configured custom /api/* callback path handles unauthenticated browser redirect without 401/404.
    let api_cb_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/callback?error=access_denied")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(api_cb_resp.status(), StatusCode::OK);
    let api_cb_body = String::from_utf8(
        axum::body::to_bytes(api_cb_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(api_cb_body.contains("Google 授权被拒绝: access_denied"));

    // Unconfigured /api/* path with OAuth-looking query still fails closed with 404.
    let unknown_api_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/other/callback?error=access_denied")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unknown_api_resp.status(), StatusCode::NOT_FOUND);

    // Pending state with a non-/api custom callback path dynamically routes the callback even
    // when server.oauth_redirect_uri points elsewhere.
    let mut custom_draft = sample_inert_oauth_draft();
    custom_draft.redirect_uri = "https://gdw.example.com/custom/oauth-done".to_string();
    {
        let mut states = state.oauth_states.lock();
        insert_oauth_state(
            &mut states,
            "pending-custom-state".to_string(),
            custom_draft,
            Utc::now(),
        );
    }
    let pending_resp = app
        .oneshot(
            Request::builder()
                .uri("/custom/oauth-done?error=user_cancelled&state=pending-custom-state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pending_resp.status(), StatusCode::OK);
    let pending_body = String::from_utf8(
        axum::body::to_bytes(pending_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(pending_body.contains("Google 授权被拒绝: user_cancelled"));
}

#[tokio::test]
async fn test_generate_oauth_url_falls_back_to_global_server_oauth_redirect_uri() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.server.oauth_redirect_uri = "https://gdw.example.com/api/auth/callback".to_string();
    cfg.oauth_draft = sample_inert_oauth_draft();
    let state = build_test_api_state(tmp.path(), &cfg);

    let mut req_draft = sample_inert_oauth_draft();
    req_draft.redirect_uri = String::new();
    let (status, body) =
        send_generate_oauth_url_request(state, "test-admin-token", &req_draft).await;
    assert_eq!(status, StatusCode::OK);
    let auth_url = body["url"].as_str().expect("url string");
    assert!(
        auth_url.contains("redirect_uri=https%3A%2F%2Fgdw.example.com%2Fapi%2Fauth%2Fcallback"),
        "expected global server.oauth_redirect_uri in auth URL, got: {}",
        auth_url
    );
}

#[test]
fn test_validate_server_oauth_redirect_uri() {
    let mut cfg = AppConfig::default();
    cfg.server.oauth_redirect_uri = "https://gdw.example.com/api/auth/callback".to_string();
    assert!(crate::api::config::validate_app_config(&cfg).is_ok());

    cfg.server.oauth_redirect_uri = "http://127.0.0.1".to_string();
    assert!(crate::api::config::validate_app_config(&cfg).is_ok());

    cfg.server.oauth_redirect_uri = "https://gdw.example.com/api/auth/callback?foo=1".to_string();
    assert!(crate::api::config::validate_app_config(&cfg).is_err());

    cfg.server.oauth_redirect_uri = "ftp://gdw.example.com/callback".to_string();
    assert!(crate::api::config::validate_app_config(&cfg).is_err());
}

#[tokio::test]
async fn test_manual_exchange_rejects_empty_client_credentials() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let req = Request::builder()
        .method("POST")
        .uri("/api/oauth/exchange")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer test-admin-token")
        .body(Body::from(
            json!({ "code_or_url": "4/0Araw-code-without-state" }).to_string(),
        ))
        .expect("build request");
    let resp = app.oneshot(req).await.expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = String::from_utf8(
        axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains("Client ID"));
}
