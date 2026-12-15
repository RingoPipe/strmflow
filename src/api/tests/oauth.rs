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
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("manual exchange router call");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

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

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone)]
struct MockGoogleConfig {
    token_status: StatusCode,
    token_body: serde_json::Value,
    about_status: StatusCode,
    about_body: serde_json::Value,
    userinfo_status: StatusCode,
    userinfo_body: serde_json::Value,
}

impl Default for MockGoogleConfig {
    fn default() -> Self {
        Self {
            token_status: StatusCode::OK,
            token_body: json!({
                "access_token": "mock-access-token",
                "refresh_token": "mock-refresh-token",
                "scope": "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email"
            }),
            about_status: StatusCode::OK,
            about_body: json!({
                "user": {
                    "emailAddress": "alice@example.com",
                    "displayName": "Alice"
                }
            }),
            userinfo_status: StatusCode::OK,
            userinfo_body: json!({
                "email": "fallback@example.com"
            }),
        }
    }
}

struct MockGoogleState {
    config: parking_lot::Mutex<MockGoogleConfig>,
    token_forms: parking_lot::Mutex<Vec<HashMap<String, String>>>,
    about_hits: std::sync::atomic::AtomicUsize,
    userinfo_hits: std::sync::atomic::AtomicUsize,
}

struct MockGoogleServer {
    base_url: String,
    state: Arc<MockGoogleState>,
    _guard: AbortOnDrop,
}

impl MockGoogleServer {
    async fn spawn(config: MockGoogleConfig) -> Self {
        use axum::extract::{Form, State as AxumState};
        use axum::routing::{get, post};

        let state = Arc::new(MockGoogleState {
            config: parking_lot::Mutex::new(config),
            token_forms: parking_lot::Mutex::new(Vec::new()),
            about_hits: std::sync::atomic::AtomicUsize::new(0),
            userinfo_hits: std::sync::atomic::AtomicUsize::new(0),
        });

        let app = axum::Router::new()
            .route(
                "/token",
                post(
                    |AxumState(st): AxumState<Arc<MockGoogleState>>,
                     Form(form): Form<HashMap<String, String>>| async move {
                        st.token_forms.lock().push(form);
                        let cfg = st.config.lock().clone();
                        (cfg.token_status, axum::Json(cfg.token_body))
                    },
                ),
            )
            .route(
                "/drive/v3/about",
                get(
                    |AxumState(st): AxumState<Arc<MockGoogleState>>| async move {
                        st.about_hits
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let cfg = st.config.lock().clone();
                        (cfg.about_status, axum::Json(cfg.about_body))
                    },
                ),
            )
            .route(
                "/oauth2/v2/userinfo",
                get(
                    |AxumState(st): AxumState<Arc<MockGoogleState>>| async move {
                        st.userinfo_hits
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let cfg = st.config.lock().clone();
                        (cfg.userinfo_status, axum::Json(cfg.userinfo_body))
                    },
                ),
            )
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock google server");
        let addr = listener.local_addr().expect("mock google server addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url: format!("http://{}", addr),
            state,
            _guard: AbortOnDrop(handle),
        }
    }

    fn about_hits(&self) -> usize {
        self.state
            .about_hits
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn userinfo_hits(&self) -> usize {
        self.state
            .userinfo_hits
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn token_forms(&self) -> Vec<HashMap<String, String>> {
        self.state.token_forms.lock().clone()
    }
}

fn build_mock_oauth_test_state(
    temp_dir: &std::path::Path,
    mock_base_url: &str,
    oauth_draft: OAuthAppDraft,
) -> ApiState {
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    cfg.oauth_draft = oauth_draft;
    build_test_api_state_with_gdrive_urls(temp_dir, &cfg, mock_base_url, mock_base_url)
}

fn sample_oauth_account(
    id: &str,
    email: &str,
    client_id: &str,
    client_secret: &str,
) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: format!("Account {}", id),
        email: email.into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: client_id.into(),
        client_secret: client_secret.into(),
        refresh_token: "existing-refresh-token".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: "https://www.googleapis.com/auth/drive.readonly".into(),
        qps_limit: Some(6.5),
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now() - chrono::Duration::days(5),
    }
}

fn sample_service_account(id: &str, email: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: format!("SA {}", id),
        email: email.into(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: "sa-client-id-should-never-copy".into(),
        client_secret: "sa-client-secret-should-never-copy".into(),
        refresh_token: String::new(),
        sa_private_key: "-----BEGIN PRIVATE KEY-----\nTEST\n-----END PRIVATE KEY-----".into(),
        sa_project_id: "demo-project-123".into(),
        sa_token_uri: "https://oauth2.googleapis.com/token".into(),
        oauth_scopes: String::new(),
        qps_limit: Some(2.0),
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now() - chrono::Duration::days(12),
    }
}

async fn send_oauth_callback_full(state: ApiState, uri: &str) -> (StatusCode, HeaderMap, String) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .expect("build oauth callback request");
    call_router(state, req).await
}

async fn send_manual_exchange_request(
    state: ApiState,
    api_token: &str,
    payload: &serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method("POST")
        .uri("/api/oauth/exchange")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(payload.to_string()))
        .expect("build manual exchange request");
    let (status, _headers, body) = call_router(state, req).await;
    let json = serde_json::from_str(&body).expect("parse manual exchange response json");
    (status, json)
}

fn assert_callback_security_headers(headers: &HeaderMap) {
    assert_eq!(
        headers
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        headers
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
}

#[tokio::test]
async fn test_generate_oauth_url_persists_new_draft_and_handles_reauth_reuse_and_sa_skip() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let state =
        build_mock_oauth_test_state(tmp.path(), "http://127.0.0.1:1", OAuthAppDraft::default());

    let oauth_acc = sample_oauth_account(
        "oauth-src-1",
        "owner@example.com",
        "reused-client-id",
        "reused-client-secret",
    );
    let sa_acc = sample_service_account("sa-src-1", "bot@demo-project.iam.gserviceaccount.com");
    state
        .coord
        .db
        .upsert_account(&oauth_acc)
        .await
        .expect("insert oauth account");
    state
        .coord
        .db
        .upsert_account(&sa_acc)
        .await
        .expect("insert service account");

    // Passing a Service Account ID with empty global draft must skip SA credentials and fail with 400
    let (sa_reuse_status, _) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &OAuthAppDraft {
            reuse_account_id: sa_acc.id.clone(),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(sa_reuse_status, StatusCode::BAD_REQUEST);

    let (sa_target_status, _) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &OAuthAppDraft {
            target_account_id: sa_acc.id.clone(),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(sa_target_status, StatusCode::BAD_REQUEST);

    // Reusing an OAuth account copies client credentials, skips login_hint backfill, and persists global draft
    let (reuse_status, reuse_body) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &OAuthAppDraft {
            account_remark: "Reused Account".into(),
            reuse_account_id: oauth_acc.id.clone(),
            scope_mode: "readwrite".into(),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reuse_status, StatusCode::OK);
    let reuse_url = url::Url::parse(reuse_body["url"].as_str().unwrap()).unwrap();
    let reuse_params: HashMap<String, String> = reuse_url.query_pairs().into_owned().collect();
    assert_eq!(
        reuse_params.get("client_id").map(String::as_str),
        Some("reused-client-id")
    );
    assert!(!reuse_params.contains_key("login_hint"));
    let saved_after_reuse = state.coord.db.load_config().unwrap().oauth_draft;
    assert_eq!(saved_after_reuse.client_id, "reused-client-id");
    assert_eq!(saved_after_reuse.client_secret, "reused-client-secret");
    assert_eq!(saved_after_reuse.account_remark, "Reused Account");
    assert!(saved_after_reuse.target_account_id.is_empty());

    // In-place re-auth backfills login_hint from target account and leaves global cfg.oauth_draft untouched
    let (reauth_status, reauth_body) = send_generate_oauth_url_request(
        state.clone(),
        "test-admin-token",
        &OAuthAppDraft {
            account_remark: "Reauth Remark Should Not Overwrite Global Draft".into(),
            target_account_id: oauth_acc.id.clone(),
            scope_mode: "readonly".into(),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reauth_status, StatusCode::OK);
    let reauth_url = url::Url::parse(reauth_body["url"].as_str().unwrap()).unwrap();
    let reauth_params: HashMap<String, String> = reauth_url.query_pairs().into_owned().collect();
    assert_eq!(
        reauth_params.get("login_hint").map(String::as_str),
        Some("owner@example.com")
    );
    assert_eq!(
        reauth_params.get("client_id").map(String::as_str),
        Some("reused-client-id")
    );
    let saved_after_reauth = state.coord.db.load_config().unwrap().oauth_draft;
    assert_eq!(saved_after_reauth.account_remark, "Reused Account");
    assert!(saved_after_reauth.target_account_id.is_empty());
}

#[tokio::test]
async fn test_oauth_callback_creates_new_account_persists_sqlite_and_evicts_token_cache() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_body: json!({
            "access_token": "new-acc-access-token",
            "refresh_token": "new-acc-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "alice&team<ops>@example.com"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());
    let draft = OAuthAppDraft {
        account_remark: "<b>Primary Drive</b>".into(),
        client_id: "new-client-id".into(),
        client_secret: "new-client-secret".into(),
        redirect_uri: "http://127.0.0.1:8686/api/oauth/callback".into(),
        scope_mode: "readwrite".into(),
        ..Default::default()
    };

    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();

    let (cb_status, cb_headers, cb_body) = send_oauth_callback_full(
        state.clone(),
        &format!(
            "/api/oauth/callback?code=code-new-123&state={}",
            state_token
        ),
    )
    .await;
    assert_eq!(cb_status, StatusCode::OK);
    assert_callback_security_headers(&cb_headers);
    assert!(cb_body.contains("Google 在线授权成功"));
    assert!(cb_body.contains("已保存账号"));
    assert!(cb_body.contains("&lt;b&gt;Primary Drive&lt;/b&gt;"));
    assert!(cb_body.contains("alice&amp;team&lt;ops&gt;@example.com"));
    assert!(!cb_body.contains("<b>Primary Drive</b>"));
    assert!(!state.oauth_states.lock().contains_key(&state_token));

    let accounts = state.coord.db.list_accounts().await.expect("list accounts");
    assert_eq!(accounts.len(), 1);
    let acc = &accounts[0];
    assert_eq!(acc.name, "<b>Primary Drive</b>");
    assert_eq!(acc.email, "alice&team<ops>@example.com");
    assert_eq!(acc.client_id, "new-client-id");
    assert_eq!(acc.client_secret, "new-client-secret");
    assert_eq!(acc.refresh_token, "new-acc-refresh-token");
    assert!(!acc.read_only_lock);
    assert!(acc
        .oauth_scopes
        .contains("https://www.googleapis.com/auth/drive"));
    assert!(!state.coord.gdrive.has_cached_access_token(&acc.id));

    assert_eq!(mock.about_hits(), 1);
    assert_eq!(mock.userinfo_hits(), 0);
    let forms = mock.token_forms();
    assert!(forms.iter().any(|f| {
        f.get("grant_type").map(String::as_str) == Some("authorization_code")
            && f.get("code").map(String::as_str) == Some("code-new-123")
            && f.get("client_id").map(String::as_str) == Some("new-client-id")
    }));
}

#[tokio::test]
async fn test_oauth_callback_inplace_reauth_updates_account_and_evicts_cached_token() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_body: json!({
            "access_token": "reauth-access-token",
            "refresh_token": "reauth-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "reauthed@example.com"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());

    let mut existing = sample_oauth_account(
        "acc-reauth-1",
        "before@example.com",
        "orig-client-id",
        "orig-client-secret",
    );
    existing.read_only_lock = false;
    let orig_created_at = existing.created_at;
    state
        .coord
        .db
        .upsert_account(&existing)
        .await
        .expect("insert existing account");

    state
        .coord
        .gdrive
        .seed_test_access_token(&existing.id, "stale-cached-token");
    assert!(state.coord.gdrive.has_cached_access_token(&existing.id));

    let reauth_draft = OAuthAppDraft {
        account_remark: "Reauth Readonly".into(),
        target_account_id: existing.id.clone(),
        scope_mode: "readonly".into(),
        ..Default::default()
    };
    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &reauth_draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();

    let (cb_status, cb_headers, cb_body) = send_oauth_callback_full(
        state.clone(),
        &format!("/api/oauth/callback?code=code-reauth&state={}", state_token),
    )
    .await;
    assert_eq!(cb_status, StatusCode::OK);
    assert_callback_security_headers(&cb_headers);
    assert!(cb_body.contains("Google 重新授权成功"));
    assert!(cb_body.contains("已原位更新账号权限与令牌"));

    let accounts = state.coord.db.list_accounts().await.expect("list accounts");
    assert_eq!(accounts.len(), 1);
    let updated = &accounts[0];
    assert_eq!(updated.id, existing.id);
    assert_eq!(updated.name, "Reauth Readonly");
    assert_eq!(updated.email, "reauthed@example.com");
    assert_eq!(updated.client_id, "orig-client-id");
    assert_eq!(updated.client_secret, "orig-client-secret");
    assert_eq!(updated.refresh_token, "reauth-refresh-token");
    assert_eq!(updated.qps_limit, Some(6.5));
    assert_eq!(updated.created_at, orig_created_at);
    assert!(updated.read_only_lock);
    assert!(!state.coord.gdrive.has_cached_access_token(&existing.id));
}

#[tokio::test]
async fn test_oauth_callback_protects_service_account_from_inplace_overwrite() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_body: json!({
            "access_token": "oauth-access-token",
            "refresh_token": "oauth-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive.readonly"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "oauth-new@example.com"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());

    let sa = sample_service_account("sa-protected-1", "sa-bot@demo.iam.gserviceaccount.com");
    state
        .coord
        .db
        .upsert_account(&sa)
        .await
        .expect("insert service account");

    let draft = OAuthAppDraft {
        account_remark: "Attempted Overwrite".into(),
        target_account_id: sa.id.clone(),
        client_id: "explicit-oauth-cid".into(),
        client_secret: "explicit-oauth-secret".into(),
        scope_mode: "readonly".into(),
        ..Default::default()
    };
    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();

    let (cb_status, cb_headers, _cb_body) = send_oauth_callback_full(
        state.clone(),
        &format!(
            "/api/oauth/callback?code=code-sa-guard&state={}",
            state_token
        ),
    )
    .await;
    assert_eq!(cb_status, StatusCode::OK);
    assert_callback_security_headers(&cb_headers);

    let sa_after = state
        .coord
        .db
        .get_account(&sa.id)
        .await
        .expect("get sa")
        .expect("sa still exists");
    assert!(sa_after.is_service_account());
    assert_eq!(sa_after.name, sa.name);
    assert_eq!(sa_after.email, sa.email);
    assert_eq!(sa_after.sa_private_key, sa.sa_private_key);
    assert_eq!(sa_after.refresh_token, "");

    let accounts = state.coord.db.list_accounts().await.expect("list accounts");
    assert_eq!(accounts.len(), 2);
    let new_oauth = accounts
        .iter()
        .find(|a| a.id != sa.id)
        .expect("new oauth account created");
    assert!(!new_oauth.is_service_account());
    assert_eq!(new_oauth.email, "oauth-new@example.com");
    assert_eq!(new_oauth.refresh_token, "oauth-refresh-token");
    assert!(!state.coord.gdrive.has_cached_access_token(&new_oauth.id));
}

#[tokio::test]
async fn test_oauth_callback_falls_back_from_drive_about_to_userinfo_email() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_body: json!({
            "access_token": "fallback-access-token",
            "refresh_token": "fallback-refresh-token",
            "scope": "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
        }),
        about_status: StatusCode::FORBIDDEN,
        about_body: json!({ "error": { "code": 403, "message": "Insufficient Permission" } }),
        userinfo_status: StatusCode::OK,
        userinfo_body: json!({ "email": "userinfo-fallback@example.com" }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());
    let draft = OAuthAppDraft {
        account_remark: "GCP Admin".into(),
        client_id: "gcp-cid".into(),
        client_secret: "gcp-secret".into(),
        scope_mode: "gcp_sa_builder".into(),
        ..Default::default()
    };

    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();

    let (cb_status, cb_headers, cb_body) = send_oauth_callback_full(
        state.clone(),
        &format!("/api/oauth/callback?code=code-fb&state={}", state_token),
    )
    .await;
    assert_eq!(cb_status, StatusCode::OK);
    assert_callback_security_headers(&cb_headers);
    assert!(cb_body.contains("userinfo-fallback@example.com"));

    assert_eq!(mock.about_hits(), 1);
    assert_eq!(mock.userinfo_hits(), 1);

    let accounts = state.coord.db.list_accounts().await.expect("list accounts");
    assert_eq!(accounts.len(), 1);
    let acc = &accounts[0];
    assert_eq!(acc.email, "userinfo-fallback@example.com");
    assert!(acc.read_only_lock);
    assert!(!state.coord.gdrive.has_cached_access_token(&acc.id));
}

#[tokio::test]
async fn test_oauth_exchange_manual_persists_redacts_response_evicts_state_and_cache() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_body: json!({
            "access_token": "manual-access-token",
            "refresh_token": "manual-refresh-secret",
            "scope": "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "manual.user@example.com"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let global_draft = OAuthAppDraft {
        account_remark: "Manual Account".into(),
        client_id: "manual-client-id".into(),
        client_secret: "manual-client-secret".into(),
        redirect_uri: "http://127.0.0.1:8686/api/oauth/callback".into(),
        scope_mode: "readwrite".into(),
        ..Default::default()
    };
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, global_draft.clone());

    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &global_draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().unwrap().to_string();
    assert!(state.oauth_states.lock().contains_key(&state_token));

    // Manual exchange via callback URL with draft omitted falls back to persisted cfg.oauth_draft
    let (ex_status, ex_body) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": format!(
                "http://127.0.0.1:8686/api/oauth/callback?code=manual-url-code&state={}",
                state_token
            )
        }),
    )
    .await;
    assert_eq!(ex_status, StatusCode::OK);
    assert!(!state.oauth_states.lock().contains_key(&state_token));

    // HTTP response must redact secrets and mask email
    let created_id = ex_body["id"].as_str().unwrap().to_string();
    assert_eq!(ex_body["client_id"].as_str(), Some(""));
    assert_eq!(ex_body["client_secret"].as_str(), Some(""));
    assert_eq!(ex_body["refresh_token"].as_str(), Some(""));
    assert_eq!(ex_body["sa_private_key"].as_str(), Some(""));
    assert_eq!(
        ex_body["email"].as_str(),
        Some(mask_email("manual.user@example.com").as_str())
    );
    assert_ne!(ex_body["email"].as_str(), Some("manual.user@example.com"));
    assert_eq!(ex_body["read_only_lock"].as_bool(), Some(false));

    // SQLite must contain full unredacted credentials and token cache must be evicted
    let stored = state
        .coord
        .db
        .get_account(&created_id)
        .await
        .expect("get account")
        .expect("account persisted");
    assert_eq!(stored.email, "manual.user@example.com");
    assert_eq!(stored.client_id, "manual-client-id");
    assert_eq!(stored.client_secret, "manual-client-secret");
    assert_eq!(stored.refresh_token, "manual-refresh-secret");
    assert!(!stored.read_only_lock);
    assert!(!state.coord.gdrive.has_cached_access_token(&created_id));

    // Manual in-place re-auth with raw code evicts pre-seeded token cache and updates row
    state
        .coord
        .gdrive
        .seed_test_access_token(&created_id, "pre-reauth-cached-token");
    assert!(state.coord.gdrive.has_cached_access_token(&created_id));
    mock.state.config.lock().token_body = json!({
        "access_token": "manual-reauth-access",
        "refresh_token": "manual-reauth-refresh",
        "scope": "https://www.googleapis.com/auth/drive.readonly"
    });

    let (re_status, re_body) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": "raw-manual-reauth-code",
            "draft": {
                "account_remark": "Manual Reauth Readonly",
                "target_account_id": created_id,
                "scope_mode": "readonly"
            }
        }),
    )
    .await;
    assert_eq!(re_status, StatusCode::OK);
    assert_eq!(re_body["id"].as_str(), Some(created_id.as_str()));
    assert_eq!(re_body["refresh_token"].as_str(), Some(""));
    assert_eq!(re_body["read_only_lock"].as_bool(), Some(true));

    let updated = state
        .coord
        .db
        .get_account(&created_id)
        .await
        .expect("get updated account")
        .expect("updated account exists");
    assert_eq!(updated.name, "Manual Reauth Readonly");
    assert_eq!(updated.refresh_token, "manual-reauth-refresh");
    assert!(updated.read_only_lock);
    assert!(!state.coord.gdrive.has_cached_access_token(&created_id));
}

#[tokio::test]
async fn test_oauth_exchange_manual_rejects_missing_code_and_malformed_url() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig::default()).await;
    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, sample_inert_oauth_draft());

    let (missing_status, missing_body) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": "https://strmflow.example.com/api/oauth/callback?state=only-state"
        }),
    )
    .await;
    assert_eq!(missing_status, StatusCode::BAD_REQUEST);
    assert!(missing_body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("code="));

    let (malformed_status, _) = send_manual_exchange_request(
        state,
        "test-admin-token",
        &json!({
            "code_or_url": "http://[::1"
        }),
    )
    .await;
    assert_eq!(malformed_status, StatusCode::BAD_REQUEST);
    assert!(mock.token_forms().is_empty());
}

#[tokio::test]
async fn test_resolve_oauth_draft_secrets_precedence_filtering_and_fallback() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let existing = OAuthAppDraft {
        client_id: "global-cid".into(),
        client_secret: "global-secret".into(),
        ..Default::default()
    };
    let state = build_mock_oauth_test_state(tmp.path(), "http://127.0.0.1:1", existing.clone());

    let target_acc = sample_oauth_account(
        "acc-target",
        "target@example.com",
        "target-cid",
        "target-secret",
    );
    let reuse_acc = sample_oauth_account(
        "acc-reuse",
        "reuse@example.com",
        "reuse-cid",
        "reuse-secret",
    );
    let sa_acc = sample_service_account("acc-sa", "sa@demo.iam.gserviceaccount.com");
    let partial_acc = sample_oauth_account("acc-partial", "partial@example.com", "", "");

    for acc in [&target_acc, &reuse_acc, &sa_acc, &partial_acc] {
        state
            .coord
            .db
            .upsert_account(acc)
            .await
            .expect("upsert test account");
    }

    // target_account_id takes precedence over reuse_account_id and backfills login_hint
    let resolved_target = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: target_acc.id.clone(),
            reuse_account_id: reuse_acc.id.clone(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_target.client_id, "target-cid");
    assert_eq!(resolved_target.client_secret, "target-secret");
    assert_eq!(resolved_target.login_hint, "target@example.com");

    // Explicit non-empty client_id, client_secret, and login_hint are retained
    let resolved_explicit = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: target_acc.id.clone(),
            client_id: "explicit-cid".into(),
            client_secret: "explicit-secret".into(),
            login_hint: "explicit@example.com".into(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_explicit.client_id, "explicit-cid");
    assert_eq!(resolved_explicit.client_secret, "explicit-secret");
    assert_eq!(resolved_explicit.login_hint, "explicit@example.com");

    // reuse_account_id copies credentials without backfilling login_hint
    let resolved_reuse = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            reuse_account_id: reuse_acc.id.clone(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_reuse.client_id, "reuse-cid");
    assert_eq!(resolved_reuse.client_secret, "reuse-secret");
    assert!(resolved_reuse.login_hint.is_empty());

    // Service Account source is filtered out and falls back to cfg.oauth_draft
    let resolved_sa_target = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: sa_acc.id.clone(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_sa_target.client_id, "global-cid");
    assert_eq!(resolved_sa_target.client_secret, "global-secret");
    assert!(resolved_sa_target.login_hint.is_empty());

    let resolved_sa_reuse = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            reuse_account_id: sa_acc.id.clone(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_sa_reuse.client_id, "global-cid");
    assert_eq!(resolved_sa_reuse.client_secret, "global-secret");
    assert!(resolved_sa_reuse.login_hint.is_empty());

    // Empty source credentials still backfill re-auth login_hint and fall back to cfg.oauth_draft
    let resolved_partial = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            target_account_id: partial_acc.id.clone(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_partial.client_id, "global-cid");
    assert_eq!(resolved_partial.client_secret, "global-secret");
    assert_eq!(resolved_partial.login_hint, "partial@example.com");

    // Nonexistent source account falls back to cfg.oauth_draft
    let resolved_missing = resolve_oauth_draft_secrets(
        &state,
        OAuthAppDraft {
            reuse_account_id: "missing-account-id".into(),
            ..Default::default()
        },
        &existing,
    )
    .await;
    assert_eq!(resolved_missing.client_id, "global-cid");
    assert_eq!(resolved_missing.client_secret, "global-secret");
}

#[test]
fn test_parse_manual_oauth_code_and_state_boundary_cases() {
    let (raw_code, raw_state) =
        parse_manual_oauth_code_and_state("plain-auth-code").expect("raw code");
    assert_eq!(raw_code, "plain-auth-code");
    assert!(raw_state.is_none());

    let (http_code, http_state) = parse_manual_oauth_code_and_state(
        "http://127.0.0.1:8686/api/oauth/callback?code=c1&state=%20st-1%20",
    )
    .expect("http url");
    assert_eq!(http_code, "c1");
    assert_eq!(http_state.as_deref(), Some("st-1"));

    let (https_code, https_state) = parse_manual_oauth_code_and_state(
        "https://strmflow.example.com/api/oauth/callback?code=c2&state=%20%20",
    )
    .expect("https url with blank state");
    assert_eq!(https_code, "c2");
    assert!(https_state.is_none());

    let (no_state_code, no_state) = parse_manual_oauth_code_and_state(
        "https://strmflow.example.com/api/oauth/callback?code=c3",
    )
    .expect("url without state");
    assert_eq!(no_state_code, "c3");
    assert!(no_state.is_none());

    let (missing_status, _) = parse_manual_oauth_code_and_state(
        "https://strmflow.example.com/api/oauth/callback?state=st-only",
    )
    .expect_err("missing code must fail");
    assert_eq!(missing_status, StatusCode::BAD_REQUEST);

    let (malformed_http_status, _) =
        parse_manual_oauth_code_and_state("http://[::1").expect_err("malformed http url");
    assert_eq!(malformed_http_status, StatusCode::BAD_REQUEST);

    let (malformed_https_status, _) =
        parse_manual_oauth_code_and_state("https://[::1").expect_err("malformed https url");
    assert_eq!(malformed_https_status, StatusCode::BAD_REQUEST);
}

#[test]
fn test_scope_has_drive_write_all_branches() {
    // Non-empty granted scope takes precedence and matches full Drive scope case-insensitively
    assert!(scope_has_drive_write(
        "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email",
        "readonly",
        &[],
    ));
    assert!(scope_has_drive_write(
        "HTTPS://WWW.GOOGLEAPIS.COM/AUTH/DRIVE",
        "readonly",
        &[],
    ));
    assert!(!scope_has_drive_write(
        "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive.file",
        "readwrite",
        &["https://www.googleapis.com/auth/drive".to_string()],
    ));

    // Empty or whitespace granted scope falls back to custom_scopes when non-empty
    assert!(scope_has_drive_write(
        "   ",
        "readonly",
        &["HTTPS://WWW.GOOGLEAPIS.COM/AUTH/DRIVE".to_string()],
    ));
    assert!(!scope_has_drive_write(
        "",
        "full_admin_all",
        &["https://www.googleapis.com/auth/drive.readonly".to_string()],
    ));

    // Empty granted scope and empty custom_scopes fall back to scope_mode
    assert!(scope_has_drive_write("", "readwrite", &[]));
    assert!(scope_has_drive_write("", "full_admin_all", &[]));
    assert!(!scope_has_drive_write("", "readonly", &[]));
    assert!(!scope_has_drive_write("", "gcp_sa_builder", &[]));
    assert!(!scope_has_drive_write("", "org_group_admin", &[]));
    assert!(!scope_has_drive_write("", "unknown_mode", &[]));
}

#[test]
fn test_apply_oauth_exchange_to_account_new_reauth_and_empty_scope_fallbacks() {
    // New account with blank remark gets default name and falls back to scope_mode readwrite
    let rw_draft = OAuthAppDraft {
        account_remark: "   ".into(),
        client_id: " cid-new ".into(),
        client_secret: " sec-new ".into(),
        scope_mode: "readwrite".into(),
        custom_scopes: Vec::new(),
        ..Default::default()
    };
    let new_rw = apply_oauth_exchange_to_account(None, &rw_draft, "ref-1".into(), String::new());
    assert!(!new_rw.id.is_empty());
    assert_eq!(new_rw.name, "Google 授权账号");
    assert_eq!(new_rw.client_id, "cid-new");
    assert_eq!(new_rw.client_secret, "sec-new");
    assert_eq!(new_rw.refresh_token, "ref-1");
    assert_eq!(new_rw.auth_type, GoogleAuthType::OAuth);
    assert!(new_rw.enabled);
    assert_eq!(new_rw.qps_limit, None);
    assert_eq!(new_rw.oauth_scopes, "");
    assert!(!new_rw.read_only_lock);

    // New account with full_admin_all and empty granted_scope also unlocks write
    let full_admin_draft = OAuthAppDraft {
        account_remark: " Admin Account ".into(),
        client_id: "cid-admin".into(),
        client_secret: "sec-admin".into(),
        scope_mode: "full_admin_all".into(),
        custom_scopes: Vec::new(),
        ..Default::default()
    };
    let new_admin =
        apply_oauth_exchange_to_account(None, &full_admin_draft, "ref-2".into(), String::new());
    assert_eq!(new_admin.name, "Admin Account");
    assert!(!new_admin.read_only_lock);

    // Empty granted_scope with custom_scopes resolves effective_scope and computes read_only_lock
    let custom_ro_draft = OAuthAppDraft {
        account_remark: "Custom RO".into(),
        client_id: "cid-ro".into(),
        client_secret: "sec-ro".into(),
        scope_mode: "readwrite".into(),
        custom_scopes: vec!["https://www.googleapis.com/auth/drive.readonly".into()],
        ..Default::default()
    };
    let new_custom_ro =
        apply_oauth_exchange_to_account(None, &custom_ro_draft, "ref-3".into(), "  ".into());
    assert_eq!(
        new_custom_ro.oauth_scopes,
        "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email"
    );
    assert!(new_custom_ro.read_only_lock);

    // Existing account with blank remark preserves original name and identity fields
    let existing = sample_oauth_account("acc-keep", "keep@example.com", "old-cid", "old-sec");
    let orig_created = existing.created_at;
    let reauth_blank_remark = OAuthAppDraft {
        account_remark: "   ".into(),
        client_id: "updated-cid".into(),
        client_secret: "updated-sec".into(),
        scope_mode: "readonly".into(),
        custom_scopes: vec!["https://www.googleapis.com/auth/drive".into()],
        ..Default::default()
    };
    let updated = apply_oauth_exchange_to_account(
        Some(existing),
        &reauth_blank_remark,
        "ref-4".into(),
        String::new(),
    );
    assert_eq!(updated.id, "acc-keep");
    assert_eq!(updated.name, "Account acc-keep");
    assert_eq!(updated.email, "keep@example.com");
    assert_eq!(updated.created_at, orig_created);
    assert_eq!(updated.qps_limit, Some(6.5));
    assert_eq!(
        updated.oauth_scopes,
        "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
    );
    assert!(!updated.read_only_lock);
}

#[tokio::test]
async fn test_manual_exchange_raw_code_uses_request_state_for_custom_redirect_uri_and_reauth() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_status: StatusCode::OK,
        token_body: json!({
            "access_token": "state-access-token",
            "refresh_token": "state-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "reauth.owner@example.com",
                "displayName": "Reauth Owner"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());

    let existing = sample_oauth_account(
        "acc-reauth-state",
        "reauth.owner@example.com",
        "reauth-cid",
        "reauth-csec",
    );
    state
        .coord
        .db
        .upsert_account(&existing)
        .await
        .expect("seed existing account");

    let custom_redirect_uri = "http://127.0.0.1:53682/";
    let reauth_draft = OAuthAppDraft {
        account_remark: "Reauth Upgraded".into(),
        target_account_id: existing.id.clone(),
        reuse_account_id: existing.id.clone(),
        redirect_uri: custom_redirect_uri.into(),
        scope_mode: "readwrite".into(),
        custom_scopes: vec!["https://www.googleapis.com/auth/drive".into()],
        ..Default::default()
    };
    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &reauth_draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().expect("state token").to_string();

    // Send a raw code with an explicit state token and a stale redirect_uri in draft;
    // the backend must resolve the pending state entry instead of using the stale URI.
    let (ex_status, ex_body) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": "4/0Araw-code-without-state-query",
            "state": state_token,
            "draft": {
                "account_remark": "Reauth Upgraded",
                "target_account_id": existing.id,
                "reuse_account_id": existing.id,
                "client_id": "",
                "client_secret": "",
                "redirect_uri": "https://stale.example.com/api/oauth/callback",
                "scope_mode": "readonly"
            }
        }),
    )
    .await;
    assert_eq!(ex_status, StatusCode::OK);
    assert_eq!(ex_body["id"].as_str(), Some("acc-reauth-state"));
    assert_eq!(ex_body["read_only_lock"].as_bool(), Some(false));
    assert!(!state.oauth_states.lock().contains_key(&state_token));

    let forms = mock.token_forms();
    let code_exchange_form = forms
        .iter()
        .find(|f| f.get("grant_type").map(String::as_str) == Some("authorization_code"))
        .expect("authorization_code token exchange form recorded");
    assert_eq!(
        code_exchange_form.get("redirect_uri").map(String::as_str),
        Some(custom_redirect_uri)
    );
    assert_eq!(
        code_exchange_form.get("code").map(String::as_str),
        Some("4/0Araw-code-without-state-query")
    );

    let stored = state
        .coord
        .db
        .get_account("acc-reauth-state")
        .await
        .expect("load updated account")
        .expect("account exists");
    assert!(!stored.read_only_lock);
    assert_eq!(stored.refresh_token, "state-refresh-token");
    assert!(stored
        .oauth_scopes
        .contains("https://www.googleapis.com/auth/drive"));
}

#[tokio::test]
async fn test_oauth_callback_trailing_slash_parity_and_security_headers() {
    use tower::ServiceExt;

    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_status: StatusCode::OK,
        token_body: json!({
            "access_token": "trailing-access-token",
            "refresh_token": "trailing-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "trailing@example.com",
                "displayName": "Trailing <User>"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());
    let app = build_router(state.clone());

    // Error parameter on trailing-slash callback escapes HTML and sets security headers
    let err_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback/?error=%3Cscript%3Ealert(1)%3C%2Fscript%3E")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(err_resp.status(), StatusCode::OK);
    assert_eq!(
        err_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        err_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let err_body = String::from_utf8(
        axum::body::to_bytes(err_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(err_body.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!err_body.contains("<script>"));

    // Missing code returns 400 with security headers
    let missing_code_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback/?state=some-state")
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

    // Missing state returns 400 with security headers
    let missing_state_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback/?code=some-code")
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

    // Valid state on trailing-slash callback completes token exchange and escapes account fields
    let mut draft = sample_inert_oauth_draft();
    draft.redirect_uri = "https://strmflow.example.com/api/oauth/callback/".into();
    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().expect("state token").to_string();

    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/oauth/callback/?code=trailing_code_123&state={}",
                    state_token
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    assert_eq!(
        ok_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(OAUTH_CALLBACK_CSP)
    );
    assert_eq!(
        ok_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let ok_body = String::from_utf8(
        axum::body::to_bytes(ok_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(ok_body.contains("Google 在线授权成功"));
    assert!(ok_body.contains("trailing@example.com"));
    assert!(!state.oauth_states.lock().contains_key(&state_token));

    // Unconfigured /api/* callback paths still fail closed with 404
    let unknown_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/oauth/other/?code=abc&state=xyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unknown_resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn test_parse_manual_oauth_code_and_state_query_styles_and_edge_cases() {
    let (code, state) = parse_manual_oauth_code_and_state("code=4%2F0Araw-code").expect("code=");
    assert_eq!(code, "4/0Araw-code");
    assert!(state.is_none());

    let (code, state) =
        parse_manual_oauth_code_and_state("code=4%2F0Aabc%3D%3D&state=st-query#fragment")
            .expect("code=&state= with fragment");
    assert_eq!(code, "4/0Aabc==");
    assert_eq!(state.as_deref(), Some("st-query"));

    let (code, state) = parse_manual_oauth_code_and_state("state=st-before&code=4/0Asecond")
        .expect("state before code");
    assert_eq!(code, "4/0Asecond");
    assert_eq!(state.as_deref(), Some("st-before"));

    let (code, state) =
        parse_manual_oauth_code_and_state("?code=4%2F0Aleadq&state=st-q#done").expect("?code=");
    assert_eq!(code, "4/0Aleadq");
    assert_eq!(state.as_deref(), Some("st-q"));

    let (code, state) = parse_manual_oauth_code_and_state(
        "/api/oauth/callback?code=4%2F0Arel&state=st-rel#section",
    )
    .expect("relative callback url");
    assert_eq!(code, "4/0Arel");
    assert_eq!(state.as_deref(), Some("st-rel"));

    let (code, state) = parse_manual_oauth_code_and_state(
        "HTTP://127.0.0.1:8686/api/oauth/callback/?code=4%2F0Aupper&state=st-up#frag",
    )
    .expect("uppercase HTTP scheme");
    assert_eq!(code, "4/0Aupper");
    assert_eq!(state.as_deref(), Some("st-up"));

    // Plain raw authorization codes containing trailing '=' padding stay untouched
    let (code, state) =
        parse_manual_oauth_code_and_state("4/0Araw-auth-code==").expect("raw code with padding");
    assert_eq!(code, "4/0Araw-auth-code==");
    assert!(state.is_none());

    let (code, state) = parse_manual_oauth_code_and_state("abc=def==").expect("raw code with =");
    assert_eq!(code, "abc=def==");
    assert!(state.is_none());

    // Empty inputs and query-style inputs missing a non-empty code must return 400
    for invalid in [
        "",
        "   ",
        "code=",
        "code=   ",
        "code=&state=st-1",
        "?code=",
        "?state=st-1",
        "/api/oauth/callback?code=&state=st-1",
        "/api/oauth/callback?state=st-1",
        "https://strmflow.example.com/api/oauth/callback?code=",
        "HTTPS://strmflow.example.com/api/oauth/callback/?code=%20%20&state=st-1",
    ] {
        let (status, _) = parse_manual_oauth_code_and_state(invalid)
            .expect_err(&format!("expected 400 for invalid input: {:?}", invalid));
        assert_eq!(status, StatusCode::BAD_REQUEST, "input: {:?}", invalid);
    }
}

#[tokio::test]
async fn test_manual_exchange_accepts_query_style_inputs_and_resolves_pending_state() {
    let mock = MockGoogleServer::spawn(MockGoogleConfig {
        token_status: StatusCode::OK,
        token_body: json!({
            "access_token": "query-access-token",
            "refresh_token": "query-refresh-token",
            "scope": "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email"
        }),
        about_body: json!({
            "user": {
                "emailAddress": "query.user@example.com",
                "displayName": "Query User"
            }
        }),
        ..Default::default()
    })
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let state = build_mock_oauth_test_state(tmp.path(), &mock.base_url, OAuthAppDraft::default());

    let custom_redirect_uri = "https://strmflow.example.com/api/oauth/callback/";
    let mut draft = sample_inert_oauth_draft();
    draft.redirect_uri = custom_redirect_uri.into();

    let (gen_status, gen_body) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status, StatusCode::OK);
    let state_token = gen_body["state"].as_str().expect("state token").to_string();

    // Empty input and empty code= must fail with 400 without consuming pending state
    let (empty_status, _) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({ "code_or_url": "   " }),
    )
    .await;
    assert_eq!(empty_status, StatusCode::BAD_REQUEST);

    let (empty_code_status, _) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({ "code_or_url": format!("code=&state={}", state_token) }),
    )
    .await;
    assert_eq!(empty_code_status, StatusCode::BAD_REQUEST);
    assert!(
        state.oauth_states.lock().contains_key(&state_token),
        "rejected query input must not consume pending state"
    );

    // Query-style code=...&state=... with percent-encoded code and fragment resolves pending draft
    let (ex_status, ex_body) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": format!("code=4%2F0Aquery-code%3D%3D&state={}#done", state_token)
        }),
    )
    .await;
    assert_eq!(ex_status, StatusCode::OK);
    let created_id = ex_body["id"].as_str().expect("created account id");
    let stored = state
        .coord
        .db
        .get_account(created_id)
        .await
        .expect("load created account")
        .expect("account exists");
    assert_eq!(stored.email, "query.user@example.com");
    assert!(!state.oauth_states.lock().contains_key(&state_token));

    let forms = mock.token_forms();
    let form = forms
        .iter()
        .find(|f| f.get("grant_type").map(String::as_str) == Some("authorization_code"))
        .expect("authorization_code form recorded");
    assert_eq!(
        form.get("code").map(String::as_str),
        Some("4/0Aquery-code==")
    );
    assert_eq!(
        form.get("redirect_uri").map(String::as_str),
        Some(custom_redirect_uri)
    );

    // Relative callback path with query parameters also resolves pending state
    let (gen_status2, gen_body2) =
        send_generate_oauth_url_request(state.clone(), "test-admin-token", &draft).await;
    assert_eq!(gen_status2, StatusCode::OK);
    let state_token2 = gen_body2["state"]
        .as_str()
        .expect("second state token")
        .to_string();

    let (ex_status2, _) = send_manual_exchange_request(
        state.clone(),
        "test-admin-token",
        &json!({
            "code_or_url": format!("/api/oauth/callback/?code=4%2F0Arel-code&state={}", state_token2)
        }),
    )
    .await;
    assert_eq!(ex_status2, StatusCode::OK);
    assert!(!state.oauth_states.lock().contains_key(&state_token2));

    let forms2 = mock.token_forms();
    assert!(forms2
        .iter()
        .any(|f| f.get("code").map(String::as_str) == Some("4/0Arel-code")));
}
