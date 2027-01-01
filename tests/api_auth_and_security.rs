mod common;

use chrono::Utc;
use common::TestHarness;
use parking_lot::Mutex;
use reqwest::header::{COOKIE, ORIGIN, RETRY_AFTER, SET_COOKIE};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::api::{
    build_router, ApiState, LoginRateLimiter, ARCHIVE_DOWNLOAD_CONCURRENCY,
    BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
    WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::models::{
    hash_password, is_password_hashed, verify_password, AlistTarget, AppConfig, CloudLinkType,
    EmbyServerConfig, FileManagerRoot, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy,
    OutboundWebhookConfig, RcloneTarget, StrmMode, SyncTask, WebhookFormat, WorkflowDefinition,
    WorkflowErrorPolicy, WorkflowNode,
};
use tempfile::TempDir;

struct ApiTestServer {
    _server_handle: tokio::task::JoinHandle<()>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    base_url: String,
    origin: String,
    client: Client,
    media_root: PathBuf,
    harness: TestHarness,
    _media_dir: TempDir,
}

impl Drop for ApiTestServer {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        self._server_handle.abort();
    }
}

impl ApiTestServer {
    async fn start() -> Self {
        let harness = TestHarness::new().await;
        let media_dir = TempDir::new().expect("create separate media temp dir");
        let media_root = media_dir.path().to_path_buf();

        // Do not wire shutdown_tx into axum::serve graceful shutdown here: tests send
        // shutdown_tx.send(true) mid-test to verify 503 shutdown responses on /readyz and webhooks.
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![media_root.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: strmflow::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: strmflow::metrics::MetricsRuntimeOverrides::default(),
            import_root: harness.temp_dir.path().to_path_buf(),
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

        let app = build_router(api_state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind api test server");
        let addr = listener.local_addr().expect("local addr");
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });

        let origin = format!("http://{}", addr);
        Self {
            harness,
            base_url: origin.clone(),
            origin,
            client: Client::new(),
            shutdown_tx,
            _media_dir: media_dir,
            media_root,
            _server_handle: server_handle,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    async fn configure_auth(&self, username: &str, password: &str, api_token: &str) {
        let mut cfg = self.harness.db.load_config().expect("load config");
        cfg.auth.enabled = true;
        cfg.auth.username = username.to_string();
        cfg.auth.password = hash_password(password);
        cfg.auth.api_token = api_token.to_string();
        self.harness
            .db
            .save_config(&cfg)
            .await
            .expect("save auth config");
    }
}

fn extract_cookie_pair(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|raw| {
            let pair = raw.split(';').next()?.trim();
            if pair.starts_with("strmflow_session=") {
                Some(pair.to_string())
            } else {
                None
            }
        })
}

#[tokio::test]
async fn test_unauthenticated_access_and_auth_status_redaction() {
    let srv = ApiTestServer::start().await;
    srv.configure_auth("superadmin", "S3cretPass!", "tok-api-auth-1")
        .await;

    // 1. Protected endpoints reject unauthenticated requests with 401 Unauthorized.
    for path in [
        "/api/overview",
        "/api/config",
        "/api/tasks",
        "/api/pools",
        "/api/system/status",
    ] {
        let resp = srv.client.get(srv.url(path)).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "unauthenticated GET {} must return 401",
            path
        );
    }

    // Wrong Bearer token and bogus session cookie must also be rejected.
    let bad_bearer = srv
        .client
        .get(srv.url("/api/overview"))
        .bearer_auth("wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_bearer.status(), StatusCode::UNAUTHORIZED);

    let bad_cookie = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, "strmflow_session=not-a-real-session")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_cookie.status(), StatusCode::UNAUTHORIZED);

    // 2. /api/auth/status must NOT leak administrator username when unauthenticated.
    let status_unauth: Value = srv
        .client
        .get(srv.url("/api/auth/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_unauth["auth_enabled"], json!(true));
    assert!(
        status_unauth.get("username").is_none(),
        "unauthenticated /api/auth/status must omit username, got: {}",
        status_unauth
    );

    // 3. Authenticated /api/auth/status includes username, and protected routes succeed.
    let status_auth: Value = srv
        .client
        .get(srv.url("/api/auth/status"))
        .bearer_auth("tok-api-auth-1")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_auth["auth_enabled"], json!(true));
    assert_eq!(status_auth["username"], json!("superadmin"));

    let overview_ok = srv
        .client
        .get(srv.url("/api/overview"))
        .bearer_auth("tok-api-auth-1")
        .send()
        .await
        .unwrap();
    assert_eq!(overview_ok.status(), StatusCode::OK);

    // 4. When auth is disabled, /api/auth/status exposes username and protected routes open.
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.auth.enabled = false;
    srv.harness.db.save_config(&cfg).await.unwrap();

    let status_disabled: Value = srv
        .client
        .get(srv.url("/api/auth/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_disabled["auth_enabled"], json!(false));
    assert_eq!(status_disabled["username"], json!("superadmin"));

    let overview_open = srv
        .client
        .get(srv.url("/api/overview"))
        .send()
        .await
        .unwrap();
    assert_eq!(overview_open.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_login_session_cookie_csrf_logout_and_rate_limiting() {
    let srv = ApiTestServer::start().await;
    srv.configure_auth("admin", "CorrectHorse123!", "tok-login-1")
        .await;

    // 1. Invalid credentials -> 401 and no session cookie issued.
    let bad_login = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "wrong-password" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_login.status(), StatusCode::UNAUTHORIZED);
    assert!(
        extract_cookie_pair(&bad_login).is_none(),
        "failed login must not set session cookie"
    );

    // 2. Valid credentials -> 200 OK with HttpOnly SameSite=Lax cookie (and Secure behind HTTPS proxy).
    let good_login = srv
        .client
        .post(srv.url("/api/auth/login"))
        .header("x-forwarded-proto", "https")
        .json(&json!({ "username": "admin", "password": "CorrectHorse123!" }))
        .send()
        .await
        .unwrap();
    assert_eq!(good_login.status(), StatusCode::OK);
    let raw_set_cookie = good_login
        .headers()
        .get(SET_COOKIE)
        .expect("Set-Cookie header on successful login")
        .to_str()
        .unwrap()
        .to_string();
    assert!(raw_set_cookie.contains("HttpOnly"));
    assert!(raw_set_cookie.contains("SameSite=Lax"));
    assert!(raw_set_cookie.contains("Path=/"));
    assert!(raw_set_cookie.contains("Secure"));

    let session_cookie = extract_cookie_pair(&good_login).expect("strmflow_session cookie");
    let login_body: Value = good_login.json().await.unwrap();
    assert_eq!(login_body["ok"], json!(true));
    assert_eq!(login_body["username"], json!("admin"));

    // 3. Session cookie authenticates GET /api/overview and /api/auth/status.
    let overview_resp = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(overview_resp.status(), StatusCode::OK);

    let status_resp: Value = srv
        .client
        .get(srv.url("/api/auth/status"))
        .header(COOKIE, &session_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_resp["username"], json!("admin"));

    // 4. Cookie-authenticated state-changing request requires same-origin CSRF headers.
    let csrf_missing = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .json(&json!({ "name": "CSRFBlockedPool" }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_missing.status(), StatusCode::FORBIDDEN);

    let csrf_cross_origin = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .header(ORIGIN, "https://evil.example")
        .json(&json!({ "name": "CSRFCrossOriginPool" }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_cross_origin.status(), StatusCode::FORBIDDEN);

    let csrf_ok = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .header(ORIGIN, &srv.origin)
        .json(&json!({ "name": "CSRFSameOriginPool" }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_ok.status(), StatusCode::OK);

    // 5. Logout revokes the session and clears cookie (Max-Age=0).
    let logout_resp = srv
        .client
        .post(srv.url("/api/auth/logout"))
        .header(COOKIE, &session_cookie)
        .header(ORIGIN, &srv.origin)
        .send()
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);
    let logout_cookie = logout_resp
        .headers()
        .get(SET_COOKIE)
        .expect("logout Set-Cookie")
        .to_str()
        .unwrap();
    assert!(logout_cookie.contains("Max-Age=0"));

    let after_logout = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);

    // 6. Login rate-limiting: 5 consecutive failures lock out the peer IP with 429 + Retry-After.
    for attempt in 1..=5 {
        let resp = srv
            .client
            .post(srv.url("/api/auth/login"))
            .json(&json!({ "username": "admin", "password": format!("bad-{}", attempt) }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "attempt {} before lockout should return 401",
            attempt
        );
    }

    // 6th attempt must be throttled with 429 Too Many Requests even with valid credentials.
    let throttled = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "CorrectHorse123!" }))
        .send()
        .await
        .unwrap();
    assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after = throttled
        .headers()
        .get(RETRY_AFTER)
        .expect("Retry-After header on 429")
        .to_str()
        .unwrap()
        .parse::<u64>()
        .expect("numeric Retry-After");
    assert!(retry_after >= 1);
    let body: Value = throttled.json().await.unwrap();
    assert!(body["retry_after_seconds"].as_u64().unwrap_or(0) >= 1);
}

#[tokio::test]
async fn test_config_secret_redaction_preservation_clearing_and_origin_binding() {
    let srv = ApiTestServer::start().await;
    let initial_token = "tok-cfg-initial-1";
    srv.configure_auth("admin", "InitialSecretPwd!", initial_token)
        .await;

    // Seed all secret-bearing configuration fields directly in SQLite.
    let mut seeded = srv.harness.db.load_config().unwrap();
    seeded.oauth_draft.client_id = "oauth-cid-secret".to_string();
    seeded.oauth_draft.client_secret = "oauth-csec-secret".to_string();
    seeded.server.metrics_token = "metrics-secret-tok".to_string();
    seeded.server.gd_webhook_secret = "gd-webhook-secret-1".to_string();
    seeded.google.proxy_url = "http://proxyuser:proxypass@proxy.example.com:8080".to_string();
    seeded.emby_webhook.callback_secret = "emby-cb-secret-1".to_string();
    seeded.telegram.bot_token = "123456:telegram-secret-token".to_string();
    seeded.wechat.proxy_url = "https://qyapi.weixin.qq.com".to_string();
    seeded.wechat.appsecret = "wechat-app-secret".to_string();
    seeded.wechat.bot_webhook_key = "wechat-bot-key".to_string();
    seeded.custom_notify.url = "https://notify.example.com/hook".to_string();
    seeded.custom_notify.headers.insert(
        "Authorization".to_string(),
        "Bearer notify-secret".to_string(),
    );
    seeded
        .custom_notify
        .headers
        .insert("X-App-Name".to_string(), "strmflow-test".to_string());
    seeded.emby_servers = vec![EmbyServerConfig {
        id: "emby-1".to_string(),
        name: "MainEmby".to_string(),
        server_type: strmflow::models::MediaServerType::Emby,
        enabled: true,
        host: "http://emby.internal:8096".to_string(),
        public_host: String::new(),
        api_key: "emby-super-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }];
    seeded.rclone_targets = vec![RcloneTarget {
        id: "rc-1".to_string(),
        name: "MainRclone".to_string(),
        enabled: true,
        host: "http://rclone.internal:5572".to_string(),
        endpoint: "/vfs/refresh".to_string(),
        username: "rcuser".to_string(),
        password: "rc-super-password".to_string(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }];
    seeded.alist_targets = vec![AlistTarget {
        id: "al-1".to_string(),
        name: "MainAlist".to_string(),
        enabled: true,
        host: "http://alist.internal:5244".to_string(),
        token: "alist-secret-token".to_string(),
        timeout_seconds: 30,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }];
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-API-Key".to_string(), "wh-header-secret".to_string());
    wh_headers.insert("X-Trace-Source".to_string(), "strmflow".to_string());
    seeded.outbound_webhooks = vec![OutboundWebhookConfig {
        id: "wh-1".to_string(),
        name: "DownstreamHook".to_string(),
        enabled: true,
        url: "https://hooks.example.com/ingest".to_string(),
        timeout_seconds: 30,
        secret: "wh-hmac-secret".to_string(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }];
    srv.harness.db.save_config(&seeded).await.unwrap();

    // Also establish a session cookie so we can verify session invalidation on password change later.
    let login_resp = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "InitialSecretPwd!" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let session_cookie = extract_cookie_pair(&login_resp).expect("session cookie");

    // 1. GET /api/config redacts all secrets and strips proxy credentials.
    let redacted: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(initial_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(redacted.auth.password.is_empty());
    assert!(redacted.auth.api_token.is_empty());
    assert!(redacted.oauth_draft.client_id.is_empty());
    assert!(redacted.oauth_draft.client_secret.is_empty());
    assert!(redacted.server.metrics_token.is_empty());
    assert!(redacted.server.gd_webhook_secret.is_empty());
    assert_eq!(redacted.google.proxy_url, "http://proxy.example.com:8080");
    assert!(redacted.emby_webhook.callback_secret.is_empty());
    assert!(redacted.telegram.bot_token.is_empty());
    assert!(redacted.wechat.appsecret.is_empty());
    assert!(redacted.wechat.bot_webhook_key.is_empty());
    assert_eq!(
        redacted
            .custom_notify
            .headers
            .get("Authorization")
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        redacted
            .custom_notify
            .headers
            .get("X-App-Name")
            .map(String::as_str),
        Some("strmflow-test")
    );
    assert!(redacted.emby_servers[0].api_key.is_empty());
    assert!(redacted.rclone_targets[0].password.is_empty());
    assert!(redacted.alist_targets[0].token.is_empty());
    assert!(redacted.outbound_webhooks[0].secret.is_empty());
    assert_eq!(
        redacted.outbound_webhooks[0]
            .headers
            .get("X-API-Key")
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        redacted.outbound_webhooks[0]
            .headers
            .get("X-Trace-Source")
            .map(String::as_str),
        Some("strmflow")
    );

    // 2. PUT /api/config sending back the redacted config preserves every secret in SQLite.
    let mut unchanged = redacted.clone();
    unchanged.server.debounce_seconds = 7;
    let put_preserve_resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(initial_token)
        .json(&unchanged)
        .send()
        .await
        .unwrap();
    assert_eq!(put_preserve_resp.status(), StatusCode::OK);
    let put_preserve_body: AppConfig = put_preserve_resp.json().await.unwrap();
    assert!(put_preserve_body.emby_servers[0].api_key.is_empty());

    let stored_after_preserve = srv.harness.db.load_config().unwrap();
    assert_eq!(stored_after_preserve.server.debounce_seconds, 7);
    assert_eq!(stored_after_preserve.auth.api_token, initial_token);
    assert!(verify_password(
        "InitialSecretPwd!",
        &stored_after_preserve.auth.password
    ));
    assert_eq!(
        stored_after_preserve.oauth_draft.client_id,
        "oauth-cid-secret"
    );
    assert_eq!(
        stored_after_preserve.oauth_draft.client_secret,
        "oauth-csec-secret"
    );
    assert_eq!(
        stored_after_preserve.server.metrics_token,
        "metrics-secret-tok"
    );
    assert_eq!(
        stored_after_preserve.server.gd_webhook_secret,
        "gd-webhook-secret-1"
    );
    assert_eq!(
        stored_after_preserve.google.proxy_url,
        "http://proxyuser:proxypass@proxy.example.com:8080"
    );
    assert_eq!(
        stored_after_preserve.emby_webhook.callback_secret,
        "emby-cb-secret-1"
    );
    assert_eq!(
        stored_after_preserve.telegram.bot_token,
        "123456:telegram-secret-token"
    );
    assert_eq!(stored_after_preserve.wechat.appsecret, "wechat-app-secret");
    assert_eq!(
        stored_after_preserve.wechat.bot_webhook_key,
        "wechat-bot-key"
    );
    assert_eq!(
        stored_after_preserve
            .custom_notify
            .headers
            .get("Authorization")
            .map(String::as_str),
        Some("Bearer notify-secret")
    );
    assert_eq!(
        stored_after_preserve.emby_servers[0].api_key,
        "emby-super-key"
    );
    assert_eq!(
        stored_after_preserve.rclone_targets[0].password,
        "rc-super-password"
    );
    assert_eq!(
        stored_after_preserve.alist_targets[0].token,
        "alist-secret-token"
    );
    assert_eq!(
        stored_after_preserve.outbound_webhooks[0].secret,
        "wh-hmac-secret"
    );
    assert_eq!(
        stored_after_preserve.outbound_webhooks[0]
            .headers
            .get("X-API-Key")
            .map(String::as_str),
        Some("wh-header-secret")
    );

    // 3. Explicit clearing (`clear_password`, `clear_secret`) and origin-change re-binding protection.
    let mut cleared_and_retargeted = put_preserve_body;
    cleared_and_retargeted.rclone_targets[0].clear_password = true;
    cleared_and_retargeted.outbound_webhooks[0].clear_secret = true;
    // Change Emby host to a different origin without supplying a new api_key -> old key must NOT carry over.
    cleared_and_retargeted.emby_servers[0].host = "http://attacker.example:8096".to_string();
    // Change outbound webhook URL to a different origin -> sensitive header must NOT carry over.
    cleared_and_retargeted.outbound_webhooks[0].url =
        "https://other-origin.example.net/hook".to_string();

    let put_clear_resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(initial_token)
        .json(&cleared_and_retargeted)
        .send()
        .await
        .unwrap();
    assert_eq!(put_clear_resp.status(), StatusCode::OK);

    let stored_after_clear = srv.harness.db.load_config().unwrap();
    assert!(
        stored_after_clear.rclone_targets[0].password.is_empty(),
        "clear_password=true must clear stored Rclone password"
    );
    assert!(
        stored_after_clear.outbound_webhooks[0].secret.is_empty(),
        "clear_secret=true must clear stored webhook secret"
    );
    assert!(
        stored_after_clear.emby_servers[0].api_key.is_empty(),
        "changing Emby host origin must NOT carry over old api_key"
    );
    assert_eq!(
        stored_after_clear.outbound_webhooks[0]
            .headers
            .get("X-API-Key")
            .map(String::as_str),
        Some(""),
        "changing webhook URL origin must NOT carry over old sensitive header"
    );

    // 4. Changing auth.password hashes it, rotates auth.api_token, and invalidates existing sessions.
    let mut pwd_change: AppConfig = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(initial_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    pwd_change.auth.password = "RotatedPassword456!".to_string();

    let put_pwd_resp = srv
        .client
        .put(srv.url("/api/config"))
        .bearer_auth(initial_token)
        .json(&pwd_change)
        .send()
        .await
        .unwrap();
    assert_eq!(put_pwd_resp.status(), StatusCode::OK);

    let stored_after_pwd = srv.harness.db.load_config().unwrap();
    assert!(is_password_hashed(&stored_after_pwd.auth.password));
    assert!(verify_password(
        "RotatedPassword456!",
        &stored_after_pwd.auth.password
    ));
    assert_ne!(stored_after_pwd.auth.api_token, initial_token);
    assert!(!stored_after_pwd.auth.api_token.is_empty());

    // Old Bearer token and old session cookie must both be rejected after rotation.
    let old_bearer = srv
        .client
        .get(srv.url("/api/overview"))
        .bearer_auth(initial_token)
        .send()
        .await
        .unwrap();
    assert_eq!(old_bearer.status(), StatusCode::UNAUTHORIZED);

    let old_cookie = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(old_cookie.status(), StatusCode::UNAUTHORIZED);

    let new_bearer = srv
        .client
        .get(srv.url("/api/overview"))
        .bearer_auth(&stored_after_pwd.auth.api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(new_bearer.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_fm_raw_security_headers_and_svg_attachment() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-fm-raw-1";
    srv.configure_auth("admin", "FmSecret123!", api_token).await;

    // Register media_root as a configured FileManagerRoot so open_raw_stream allows reading it.
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.file_manager_roots = vec![FileManagerRoot {
        id: "root-1".to_string(),
        name: "TestMedia".to_string(),
        path: srv.media_root.to_string_lossy().to_string(),
    }];
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Create an SVG file and a PNG file inside media_root.
    let svg_path = srv.media_root.join("vector.svg");
    std::fs::write(
        &svg_path,
        br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#,
    )
    .unwrap();

    let png_path = srv.media_root.join("poster.png");
    std::fs::write(&png_path, b"\x89PNG\r\n\x1a\nfake-png-bytes").unwrap();

    // 1. SVG file must carry strict sandbox CSP, nosniff, no-store, AND Content-Disposition: attachment.
    let svg_resp = srv
        .client
        .get(srv.url("/api/fm/raw"))
        .bearer_auth(api_token)
        .query(&[
            ("medium", "local"),
            ("item_id", svg_path.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(svg_resp.status(), StatusCode::OK);
    assert_eq!(
        svg_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );
    assert_eq!(
        svg_resp
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        svg_resp
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        svg_resp
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok()),
        Some("attachment"),
        "SVG served by /api/fm/raw must force Content-Disposition: attachment"
    );

    // 2. Safe raster image (PNG) carries CSP + nosniff + image/png without attachment disposition.
    let png_resp = srv
        .client
        .get(srv.url("/api/fm/raw"))
        .bearer_auth(api_token)
        .query(&[
            ("medium", "local"),
            ("item_id", png_path.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(png_resp.status(), StatusCode::OK);
    assert_eq!(
        png_resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(
        png_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );
    assert_eq!(
        png_resp
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert!(
        png_resp.headers().get("content-disposition").is_none(),
        "safe raster PNG should render inline without attachment disposition"
    );

    // 3. Reading a file outside allowed local roots must fail with 403 Forbidden.
    let outside_dir = TempDir::new().unwrap();
    let outside_file = outside_dir.path().join("secret.txt");
    std::fs::write(&outside_file, b"top-secret").unwrap();

    let denied_resp = srv
        .client
        .get(srv.url("/api/fm/raw"))
        .bearer_auth(api_token)
        .query(&[
            ("medium", "local"),
            ("item_id", outside_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(denied_resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_workflow_webhook_auth_and_gd_webhook_fail_closed() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-webhooks-1";
    srv.configure_auth("admin", "HookPass123!", api_token).await;

    // Seed an enabled workflow and a disabled workflow.
    let enabled_wf = WorkflowDefinition {
        id: "wf_hook_enabled".to_string(),
        name: "WebhookEnabled".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-secret-initial".to_string(),
        nodes: vec![WorkflowNode {
            id: "trig_1".to_string(),
            kind: "trigger_webhook".to_string(),
            label: "WebhookTrigger".to_string(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    let disabled_wf = WorkflowDefinition {
        id: "wf_hook_disabled".to_string(),
        name: "WebhookDisabled".to_string(),
        enabled: false,
        webhook_token: "wf-secret-disabled".to_string(),
        ..enabled_wf.clone()
    };
    srv.harness.db.upsert_workflow(&enabled_wf).await.unwrap();
    srv.harness.db.upsert_workflow(&disabled_wf).await.unwrap();

    // 1. Workflow webhook trigger auth checks.
    let unknown_wf = srv
        .client
        .post(srv.url("/api/workflows/does_not_exist/trigger"))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown_wf.status(), StatusCode::NOT_FOUND);

    let disabled_resp = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_disabled/trigger"))
        .header("x-workflow-token", "wf-secret-disabled")
        .send()
        .await
        .unwrap();
    assert_eq!(disabled_resp.status(), StatusCode::FORBIDDEN);

    let missing_tok = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_tok.status(), StatusCode::FORBIDDEN);

    let wrong_tok = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger"))
        .header("x-workflow-token", "wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_tok.status(), StatusCode::FORBIDDEN);

    // Valid token via header succeeds.
    let header_ok = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger"))
        .header("x-workflow-token", "wf-secret-initial")
        .json(&json!({ "source": "header" }))
        .send()
        .await
        .unwrap();
    assert_eq!(header_ok.status(), StatusCode::OK);
    let header_run: Value = header_ok.json().await.unwrap();
    assert_eq!(header_run["status"], json!("success"));

    // Valid token via query parameter succeeds.
    let query_ok = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger?token=wf-secret-initial"))
        .json(&json!({ "source": "query" }))
        .send()
        .await
        .unwrap();
    assert_eq!(query_ok.status(), StatusCode::OK);

    // Rotate token via protected API -> old token fails (403), new token succeeds (200).
    let rotate_resp = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/rotate-token"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(rotate_resp.status(), StatusCode::OK);
    let rotated: WorkflowDefinition = rotate_resp.json().await.unwrap();
    assert!(!rotated.webhook_token.is_empty());
    assert_ne!(rotated.webhook_token, "wf-secret-initial");

    let old_tok_after_rotate = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger"))
        .header("x-workflow-token", "wf-secret-initial")
        .send()
        .await
        .unwrap();
    assert_eq!(old_tok_after_rotate.status(), StatusCode::FORBIDDEN);

    let new_tok_after_rotate = srv
        .client
        .post(srv.url("/api/workflows/wf_hook_enabled/trigger"))
        .header("x-workflow-token", &rotated.webhook_token)
        .send()
        .await
        .unwrap();
    assert_eq!(new_tok_after_rotate.status(), StatusCode::OK);

    // 2. Google Drive webhook fail-closed secret verification.
    srv.harness.seed_account("acc_gd").await;
    let mut drv = srv.harness.seed_drive("drv_gd", "acc_gd", "tok_0").await;
    drv.watch_channel_id = "ch_gd_1".to_string();
    drv.watch_resource_id = "res_gd_1".to_string();
    srv.harness.db.upsert_drive(&drv).await.unwrap();

    // Empty configured secret must fail closed (403), even if client sends empty token.
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.server.gd_webhook_secret = String::new();
    srv.harness.db.save_config(&cfg).await.unwrap();

    let empty_secret_resp = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_gd_1")
        .header("x-goog-channel-token", "")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(empty_secret_resp.status(), StatusCode::FORBIDDEN);

    // Configure non-empty secret: missing or wrong token -> 403.
    cfg.server.gd_webhook_secret = "gd-super-secret".to_string();
    srv.harness.db.save_config(&cfg).await.unwrap();

    let missing_gd_tok = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_gd_1")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(missing_gd_tok.status(), StatusCode::FORBIDDEN);

    let wrong_gd_tok = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_gd_1")
        .header("x-goog-channel-token", "not-the-secret")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_gd_tok.status(), StatusCode::FORBIDDEN);

    // Valid secret + unknown channel -> 204 No Content.
    let unknown_ch = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_nonexistent")
        .header("x-goog-channel-token", "gd-super-secret")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(unknown_ch.status(), StatusCode::NO_CONTENT);

    // Valid secret + known channel + sync handshake -> 200 OK.
    let valid_sync = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_gd_1")
        .header("x-goog-channel-token", "gd-super-secret")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(valid_sync.status(), StatusCode::OK);

    // Shutdown/draining state -> 503 Service Unavailable.
    let _ = srv.shutdown_tx.send(true);
    let draining_gd = srv
        .client
        .post(srv.url("/gd-webhook"))
        .header("x-goog-channel-id", "ch_gd_1")
        .header("x-goog-channel-token", "gd-super-secret")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(draining_gd.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_health_metrics_and_crud_smoke() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-smoke-1";
    srv.configure_auth("admin", "SmokePass123!", api_token)
        .await;

    // 1. Health & readiness endpoints (unauthenticated).
    let health_resp = srv.client.get(srv.url("/healthz")).send().await.unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let health_body: Value = health_resp.json().await.unwrap();
    assert_eq!(health_body["status"], json!("ok"));

    let ready_resp = srv.client.get(srv.url("/readyz")).send().await.unwrap();
    assert_eq!(ready_resp.status(), StatusCode::OK);
    let ready_body: Value = ready_resp.json().await.unwrap();
    assert_eq!(ready_body["status"], json!("ready"));

    // 2. Metrics endpoint: auth.api_token fallback, dedicated metrics_token, and disabled=404.
    let metrics_unauth = srv.client.get(srv.url("/metrics")).send().await.unwrap();
    assert_eq!(metrics_unauth.status(), StatusCode::UNAUTHORIZED);

    let metrics_api_tok = srv
        .client
        .get(srv.url("/metrics"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(metrics_api_tok.status(), StatusCode::OK);
    let metrics_ct = metrics_api_tok
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(metrics_ct.starts_with("text/plain"));

    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.server.metrics_token = "dedicated-metrics-secret".to_string();
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Once dedicated metrics_token is set, auth.api_token must be rejected.
    let metrics_wrong_tok = srv
        .client
        .get(srv.url("/metrics"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap();
    assert_eq!(metrics_wrong_tok.status(), StatusCode::UNAUTHORIZED);

    let metrics_dedicated = srv
        .client
        .get(srv.url("/metrics"))
        .bearer_auth("dedicated-metrics-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(metrics_dedicated.status(), StatusCode::OK);

    cfg.server.metrics_enabled = false;
    srv.harness.db.save_config(&cfg).await.unwrap();
    let metrics_disabled = srv
        .client
        .get(srv.url("/metrics"))
        .bearer_auth("dedicated-metrics-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(metrics_disabled.status(), StatusCode::NOT_FOUND);

    // 3. System status & overview smoke check.
    let sys_status: Value = srv
        .client
        .get(srv.url("/api/system/status"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sys_status["status"], json!("online"));
    assert_eq!(sys_status["db_ok"], json!(true));

    // 4. Account pool CRUD lifecycle via HTTP API.
    let created_pool: Value = srv
        .client
        .post(srv.url("/api/pools"))
        .bearer_auth(api_token)
        .json(&json!({
            "name": "PrimaryPool",
            "description": "Initial description",
            "account_ids": ["acc-a", "acc-b", "acc-a"],
            "max_concurrency": 6,
            "cooldown_base_secs": 20
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pool_id = created_pool["id"].as_str().expect("pool id").to_string();
    assert_eq!(created_pool["name"], json!("PrimaryPool"));
    assert_eq!(created_pool["account_ids"], json!(["acc-a", "acc-b"]));

    let updated_pool: Value = srv
        .client
        .put(srv.url(&format!("/api/pools/{}", pool_id)))
        .bearer_auth(api_token)
        .json(&json!({
            "name": "PrimaryPoolUpdated",
            "description": "Updated description",
            "account_ids": ["acc-b"],
            "max_concurrency": 8,
            "cooldown_base_secs": 30
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(updated_pool["name"], json!("PrimaryPoolUpdated"));

    let listed_pools: Value = srv
        .client
        .get(srv.url("/api/pools"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed_pools["pools"].as_array().unwrap().len(), 1);
    assert_eq!(listed_pools["pools"][0]["id"], json!(pool_id));

    let deleted_pool: Value = srv
        .client
        .delete(srv.url(&format!("/api/pools/{}", pool_id)))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(deleted_pool["ok"], json!(true));

    let pools_after_delete: Value = srv
        .client
        .get(srv.url("/api/pools"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(pools_after_delete["pools"].as_array().unwrap().is_empty());

    // 5. Sync task CRUD lifecycle via HTTP API.
    let task_out_dir = srv.media_root.join("strm_task_out");
    std::fs::create_dir_all(&task_out_dir).unwrap();

    let new_task = SyncTask {
        id: String::new(),
        name: "MoviesTask".to_string(),
        enabled: true,
        drive_id: "drv_smoke".to_string(),
        cloud_monitor_path: "/Movies".to_string(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: task_out_dir.to_string_lossy().to_string(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 60,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 4,
        meta_upload_streams: 2,
        meta_upload_cap: 4,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244/d".to_string(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv,.mp4".to_string(),
        min_video_size_mb: 10,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo,.srt".to_string(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".to_string(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };

    let create_task_resp = srv
        .client
        .post(srv.url("/api/tasks"))
        .bearer_auth(api_token)
        .json(&new_task)
        .send()
        .await
        .unwrap();
    assert_eq!(create_task_resp.status(), StatusCode::OK);
    let mut created_task: SyncTask = create_task_resp.json().await.unwrap();
    assert!(!created_task.id.is_empty());
    assert_eq!(created_task.name, "MoviesTask");

    created_task.name = "MoviesTaskUpdated".to_string();
    created_task.enabled = false;
    let update_task_resp = srv
        .client
        .put(srv.url(&format!("/api/tasks/{}", created_task.id)))
        .bearer_auth(api_token)
        .json(&created_task)
        .send()
        .await
        .unwrap();
    assert_eq!(update_task_resp.status(), StatusCode::OK);
    let updated_task: SyncTask = update_task_resp.json().await.unwrap();
    assert_eq!(updated_task.name, "MoviesTaskUpdated");
    assert!(!updated_task.enabled);

    let listed_tasks: Vec<SyncTask> = srv
        .client
        .get(srv.url("/api/tasks"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed_tasks.len(), 1);
    assert_eq!(listed_tasks[0].id, created_task.id);

    let overview: Value = srv
        .client
        .get(srv.url("/api/overview"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(overview["total_tasks"], json!(1));
    assert_eq!(overview["enabled_tasks"], json!(0));

    let delete_task_resp: Value = srv
        .client
        .delete(srv.url(&format!("/api/tasks/{}", created_task.id)))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(delete_task_resp["ok"], json!(true));

    let tasks_after_delete: Vec<SyncTask> = srv
        .client
        .get(srv.url("/api/tasks"))
        .bearer_auth(api_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tasks_after_delete.is_empty());

    // 6. Readiness flips to 503 draining when shutdown signal fires.
    let _ = srv.shutdown_tx.send(true);
    let draining_resp = srv.client.get(srv.url("/readyz")).send().await.unwrap();
    assert_eq!(draining_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let draining_body: Value = draining_resp.json().await.unwrap();
    assert_eq!(draining_body["status"], json!("draining"));
}

#[tokio::test]
async fn test_domain_restriction_and_csrf_referer_sec_fetch_boundaries() {
    let srv = ApiTestServer::start().await;
    srv.configure_auth("admin", "StrongPass123!", "tok-domain-csrf")
        .await;

    // Login to obtain a valid session cookie for CSRF boundary checks.
    let login_resp = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "StrongPass123!" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let session_cookie = extract_cookie_pair(&login_resp).expect("session cookie");

    // Sec-Fetch-Site: cross-site must be rejected even when Origin is absent.
    let cross_site = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .header("sec-fetch-site", "cross-site")
        .json(&json!({ "name": "BlockedCrossSite" }))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_site.status(), StatusCode::FORBIDDEN);

    // Cross-origin Referer without Origin must be rejected.
    let cross_referer = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .header("referer", "https://evil.example/attack")
        .json(&json!({ "name": "BlockedCrossReferer" }))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_referer.status(), StatusCode::FORBIDDEN);

    // Same-origin Referer fallback without Origin must be accepted.
    let same_referer = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &session_cookie)
        .header("referer", format!("{}/pools", srv.origin))
        .json(&json!({ "name": "AllowedSameReferer" }))
        .send()
        .await
        .unwrap();
    assert_eq!(same_referer.status(), StatusCode::OK);

    // Enable domain restriction and verify Host/X-Forwarded-Host enforcement and exempt paths.
    let mut cfg = srv.harness.db.load_config().unwrap();
    cfg.server.restrict_to_domain = true;
    cfg.server.public_url = "https://panel.example.com".to_string();
    srv.harness.db.save_config(&cfg).await.unwrap();

    // Direct loopback Host does not match panel.example.com -> 403 Forbidden.
    let blocked_api = srv
        .client
        .get(srv.url("/api/auth/status"))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked_api.status(), StatusCode::FORBIDDEN);

    // Health endpoints stay 200 OK unauthenticated under restrict_to_domain, while /metrics
    // bypasses domain restriction (401 unauthenticated, 200 OK with Bearer token).
    for exempt in ["/healthz", "/readyz"] {
        let resp = srv.client.get(srv.url(exempt)).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "exempt path {} must stay accessible under restrict_to_domain",
            exempt
        );
    }
    let metrics_unauth = srv.client.get(srv.url("/metrics")).send().await.unwrap();
    assert_eq!(
        metrics_unauth.status(),
        StatusCode::UNAUTHORIZED,
        "/metrics must bypass 403 domain restriction and reach auth check"
    );
    let metrics_auth = srv
        .client
        .get(srv.url("/metrics"))
        .bearer_auth("tok-domain-csrf")
        .send()
        .await
        .unwrap();
    assert_eq!(
        metrics_auth.status(),
        StatusCode::OK,
        "authenticated /metrics must succeed even with mismatched Host"
    );

    // Matching X-Forwarded-Host is permitted through the domain restriction middleware.
    let forwarded_ok = srv
        .client
        .get(srv.url("/api/auth/status"))
        .header("x-forwarded-host", "panel.example.com, internal-proxy")
        .send()
        .await
        .unwrap();
    assert_eq!(forwarded_ok.status(), StatusCode::OK);

    // Disable domain restriction and verify auth fails closed when api_token is cleared.
    cfg.server.restrict_to_domain = false;
    cfg.auth.api_token.clear();
    srv.harness.db.save_config(&cfg).await.unwrap();

    let empty_token_resp = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(empty_token_resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_multi_session_isolation_malformed_credentials_and_origin_null_csrf() {
    let srv = ApiTestServer::start().await;
    srv.configure_auth("admin", "StrongPass123!", "tok-multi-sess")
        .await;

    // Concurrent valid logins must succeed and issue independent session tokens.
    let (resp_a, resp_b) = tokio::join!(
        srv.client
            .post(srv.url("/api/auth/login"))
            .json(&json!({ "username": "admin", "password": "StrongPass123!" }))
            .send(),
        srv.client
            .post(srv.url("/api/auth/login"))
            .json(&json!({ "username": "admin", "password": "StrongPass123!" }))
            .send(),
    );
    let resp_a = resp_a.expect("login A response");
    let resp_b = resp_b.expect("login B response");
    assert_eq!(resp_a.status(), StatusCode::OK);
    assert_eq!(resp_b.status(), StatusCode::OK);

    let cookie_a = extract_cookie_pair(&resp_a).expect("session cookie A");
    let cookie_b = extract_cookie_pair(&resp_b).expect("session cookie B");
    assert_ne!(
        cookie_a, cookie_b,
        "concurrent logins must generate distinct session tokens"
    );

    // Malformed Authorization headers and forged cookies must be rejected with 401.
    for bad_auth in [
        "Bearer ",
        "Bearer wrong-token",
        "Basic YWRtaW46cGFzcw==",
        "Token tok-multi-sess",
    ] {
        let resp = srv
            .client
            .get(srv.url("/api/overview"))
            .header(reqwest::header::AUTHORIZATION, bad_auth)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "malformed Authorization header {:?} must be rejected",
            bad_auth
        );
    }

    for bad_cookie in [
        "strmflow_session=",
        "strmflow_session=not-a-valid-session-token",
        "other_cookie=abc",
    ] {
        let resp = srv
            .client
            .get(srv.url("/api/overview"))
            .header(COOKIE, bad_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "invalid cookie {:?} must be rejected",
            bad_cookie
        );
    }

    // Origin: null (sandboxed iframe / data URL) must be blocked on cookie-authenticated mutations.
    let origin_null_post = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &cookie_a)
        .header(ORIGIN, "null")
        .json(&json!({ "name": "BlockedNullOrigin" }))
        .send()
        .await
        .unwrap();
    assert_eq!(origin_null_post.status(), StatusCode::FORBIDDEN);

    // Safe GET requests with a valid session cookie remain allowed even with Origin: null.
    let origin_null_get = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &cookie_a)
        .header(ORIGIN, "null")
        .send()
        .await
        .unwrap();
    assert_eq!(origin_null_get.status(), StatusCode::OK);

    // Logging out session A must revoke only session A while session B remains usable.
    let logout_a = srv
        .client
        .post(srv.url("/api/auth/logout"))
        .header(COOKIE, &cookie_a)
        .header(ORIGIN, &srv.origin)
        .send()
        .await
        .unwrap();
    assert_eq!(logout_a.status(), StatusCode::OK);

    let after_logout_a = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &cookie_a)
        .send()
        .await
        .unwrap();
    assert_eq!(after_logout_a.status(), StatusCode::UNAUTHORIZED);

    let still_valid_b = srv
        .client
        .get(srv.url("/api/overview"))
        .header(COOKIE, &cookie_b)
        .send()
        .await
        .expect("session B overview request");
    assert_eq!(still_valid_b.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_security_headers_cache_control_and_api_fallback_404_boundaries() {
    let srv = ApiTestServer::start().await;
    let api_token = "tok-sec-headers-1";
    srv.configure_auth("admin", "SecHeadersPass123!", api_token)
        .await;

    let assert_global_security_headers = |resp: &reqwest::Response, label: &str| {
        assert_eq!(
            resp.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff"),
            "{label}: missing nosniff header"
        );
        assert_eq!(
            resp.headers()
                .get("x-frame-options")
                .and_then(|v| v.to_str().ok()),
            Some("DENY"),
            "{label}: missing X-Frame-Options: DENY"
        );
        assert_eq!(
            resp.headers()
                .get("referrer-policy")
                .and_then(|v| v.to_str().ok()),
            Some("strict-origin-when-cross-origin"),
            "{label}: missing Referrer-Policy"
        );
        assert!(
            resp.headers().get("permissions-policy").is_some(),
            "{label}: missing Permissions-Policy"
        );
    };

    // Public health and auth status endpoints carry global security headers.
    let health = srv
        .client
        .get(srv.url("/healthz"))
        .send()
        .await
        .expect("GET /healthz");
    assert_eq!(health.status(), StatusCode::OK);
    assert_global_security_headers(&health, "/healthz");

    let auth_status = srv
        .client
        .get(srv.url("/api/auth/status"))
        .send()
        .await
        .expect("GET /api/auth/status");
    assert_eq!(auth_status.status(), StatusCode::OK);
    assert_global_security_headers(&auth_status, "/api/auth/status");
    assert_eq!(
        auth_status
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "/api/auth/status must set Cache-Control: no-store"
    );

    // Sensitive config endpoint enforces Cache-Control: no-store and global security headers.
    let config_resp = srv
        .client
        .get(srv.url("/api/config"))
        .bearer_auth(api_token)
        .send()
        .await
        .expect("GET /api/config");
    assert_eq!(config_resp.status(), StatusCode::OK);
    assert_global_security_headers(&config_resp, "/api/config");
    assert_eq!(
        config_resp
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "/api/config must set Cache-Control: no-store"
    );

    // Unknown /api/* routes return structured 404 JSON with Cache-Control: no-store instead of SPA HTML.
    for resp in [
        srv.client
            .get(srv.url("/api/nonexistent-endpoint-probe"))
            .send()
            .await
            .expect("unauthenticated GET unknown /api route"),
        srv.client
            .get(srv.url("/api/nonexistent-endpoint-probe"))
            .bearer_auth(api_token)
            .send()
            .await
            .expect("authenticated GET unknown /api route"),
    ] {
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert_global_security_headers(&resp, "404 /api fallback");
        assert_eq!(
            resp.headers()
                .get(reqwest::header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let missing_body: Value = resp.json().await.expect("parse 404 /api fallback JSON");
        assert_eq!(missing_body["error"], json!("Not Found"));
    }

    // Cross-site Sec-Fetch-Site blocks cookie mutations even without Origin/Referer, while Bearer mutations remain exempt.
    let login = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "SecHeadersPass123!" }))
        .send()
        .await
        .expect("login for CSRF boundary check");
    assert_eq!(login.status(), StatusCode::OK);
    let cookie = extract_cookie_pair(&login).expect("session cookie");

    let cross_site_cookie = srv
        .client
        .post(srv.url("/api/pools"))
        .header(COOKIE, &cookie)
        .header("sec-fetch-site", "cross-site")
        .json(&json!({ "name": "BlockedCrossSite" }))
        .send()
        .await
        .expect("cookie mutation with cross-site Sec-Fetch-Site");
    assert_eq!(cross_site_cookie.status(), StatusCode::FORBIDDEN);

    let cross_site_bearer = srv
        .client
        .post(srv.url("/api/pools"))
        .bearer_auth(api_token)
        .header("sec-fetch-site", "cross-site")
        .json(&json!({ "name": "AllowedBearerPool" }))
        .send()
        .await
        .expect("bearer mutation with cross-site Sec-Fetch-Site");
    assert_eq!(cross_site_bearer.status(), StatusCode::OK);
}
