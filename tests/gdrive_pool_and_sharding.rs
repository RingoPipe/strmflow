mod common;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use strmflow::gdrive::{
    auto_cloud_write_streams, auto_meta_download_streams, count_distinct_projects,
    hard_tree_stream_cap, recommended_tree_stream_cap, GoogleDriveHub, PoolErrorKind,
    PooledPullPlan, RampDecision, RampUpCalibrator, TimeShard,
};
use strmflow::job_control::JobControl;
use strmflow::models::{
    validate_google_token_uri, GoogleAccount, GoogleAuthType, PoolScheduleStrategy,
};
use tokio::sync::{Barrier, Notify};

fn make_oauth_account(id: &str, read_only: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: format!("OAuth-{}", id),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: format!("cid-{}", id),
        client_secret: "csec-test".to_string(),
        refresh_token: format!("rtok-{}", id),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: Utc::now(),
    }
}

fn make_sa_account(
    id: &str,
    email: &str,
    project_id: &str,
    private_key_pem: &str,
    read_only: bool,
) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: format!("SA-{}", id),
        email: email.to_string(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: private_key_pem.to_string(),
        sa_project_id: project_id.to_string(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: Utc::now(),
    }
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::to_string)
}

async fn spawn_router(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local mock server on 127.0.0.1:0");
    let addr = listener.local_addr().expect("mock server local_addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), handle)
}

// ============================================================================
// 1. Single-flight OAuth/SA token caching, coalescing, and cache invalidation
// ============================================================================

#[derive(Default)]
struct OAuthMockState {
    token_calls: AtomicUsize,
    gate: Mutex<Option<(Arc<Notify>, Arc<Notify>)>>,
    next_code_response: Mutex<Option<(StatusCode, Value)>>,
}

async fn handle_oauth_token(
    State(state): State<Arc<OAuthMockState>>,
    body: String,
) -> impl IntoResponse {
    if body.contains("grant_type=authorization_code") {
        if let Some((status, payload)) = state.next_code_response.lock().take() {
            return (status, Json(payload));
        }
        return (
            StatusCode::OK,
            Json(json!({
                "access_token": "code_access_1",
                "refresh_token": "code_refresh_1",
                "scope": "https://www.googleapis.com/auth/drive.readonly"
            })),
        );
    }

    let gate = state.gate.lock().take();
    if let Some((arrived, proceed)) = gate {
        arrived.notify_one();
        proceed.notified().await;
    }

    let seq = state.token_calls.fetch_add(1, Ordering::SeqCst) + 1;
    (
        StatusCode::OK,
        Json(json!({
            "access_token": format!("oauth_tok_{}", seq),
            "expires_in": 3600,
            "token_type": "Bearer"
        })),
    )
}

#[tokio::test]
async fn test_oauth_single_flight_token_caching_coalescing_and_invalidation() {
    let state = Arc::new(OAuthMockState::default());
    let app = Router::new()
        .route("/token", post(handle_oauth_token))
        .with_state(state.clone());
    let (base_url, _server) = spawn_router(app).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url)
        .expect("create GoogleDriveHub");
    let acc = make_oauth_account("oauth_sf", true);

    // 1. Cold-cache burst: 8 concurrent callers coalesce into a single POST /token.
    let arrived = Arc::new(Notify::new());
    let proceed = Arc::new(Notify::new());
    *state.gate.lock() = Some((arrived.clone(), proceed.clone()));

    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::with_capacity(8);
    for _ in 0..8 {
        let hub_c = hub.clone();
        let acc_c = acc.clone();
        let bar_c = barrier.clone();
        handles.push(tokio::spawn(async move {
            bar_c.wait().await;
            hub_c.auth().get_access_token(&acc_c, false).await
        }));
    }

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("first token request should reach mock /token");
    tokio::time::sleep(Duration::from_millis(30)).await;
    proceed.notify_one();

    let mut tokens = Vec::with_capacity(8);
    for h in handles {
        tokens.push(h.await.unwrap().expect("token fetch should succeed"));
    }
    assert!(
        tokens.iter().all(|t| t == "oauth_tok_1"),
        "all coalesced callers must receive oauth_tok_1, got: {:?}",
        tokens
    );
    assert_eq!(
        state.token_calls.load(Ordering::SeqCst),
        1,
        "cold-cache burst must hit /token exactly once"
    );

    // 2. Warm cache serves immediately without hitting /token.
    let cached = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(cached, "oauth_tok_1");
    assert_eq!(state.token_calls.load(Ordering::SeqCst), 1);

    // 3. Concurrent force_refresh=true callers coalesce into a single refresh.
    let arrived2 = Arc::new(Notify::new());
    let proceed2 = Arc::new(Notify::new());
    *state.gate.lock() = Some((arrived2.clone(), proceed2.clone()));

    let barrier2 = Arc::new(Barrier::new(4));
    let mut force_handles = Vec::with_capacity(4);
    for _ in 0..4 {
        let hub_c = hub.clone();
        let acc_c = acc.clone();
        let bar_c = barrier2.clone();
        force_handles.push(tokio::spawn(async move {
            bar_c.wait().await;
            hub_c.auth().get_access_token(&acc_c, true).await
        }));
    }

    tokio::time::timeout(Duration::from_secs(5), arrived2.notified())
        .await
        .expect("forced refresh request should reach mock /token");
    tokio::time::sleep(Duration::from_millis(100)).await;
    proceed2.notify_one();

    let mut refreshed = Vec::with_capacity(4);
    for h in force_handles {
        refreshed.push(h.await.unwrap().expect("forced refresh should succeed"));
    }
    assert!(
        refreshed.iter().all(|t| t == "oauth_tok_2"),
        "all forced refresh callers must share oauth_tok_2, got: {:?}",
        refreshed
    );
    assert_eq!(
        state.token_calls.load(Ordering::SeqCst),
        2,
        "concurrent force_refresh calls must coalesce into one /token call"
    );

    // 4. invalidate_account_cache evicts token so next non-forced call refreshes.
    hub.invalidate_account_cache(&acc.id);
    let after_inv = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(after_inv, "oauth_tok_3");
    assert_eq!(state.token_calls.load(Ordering::SeqCst), 3);

    // 5. exchange_oauth_code happy path and error handling against local /token.
    let (access, refresh, scope) = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "auth_code_1")
        .await
        .expect("exchange_oauth_code should succeed");
    assert_eq!(access, "code_access_1");
    assert_eq!(refresh, "code_refresh_1");
    assert_eq!(scope, "https://www.googleapis.com/auth/drive.readonly");

    *state.next_code_response.lock() = Some((
        StatusCode::BAD_REQUEST,
        json!({ "error": "invalid_grant", "error_description": "Code expired" }),
    ));
    let err = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "expired_code")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("invalid_grant"),
        "expected invalid_grant in error, got: {}",
        err
    );
}

#[tokio::test]
async fn test_service_account_parsing_jwt_signing_token_uri_validation_and_cache() {
    let pem = common::test_sa_private_key_pem();

    // 1. Parse concatenated JSON objects and JSON array formats.
    let single_a = json!({
        "type": "service_account",
        "project_id": "proj-one",
        "client_email": "sa-a@proj-one.iam.gserviceaccount.com",
        "private_key": pem,
        "token_uri": "https://oauth2.googleapis.com/token"
    });
    let single_b = json!({
        "type": "service_account",
        "project_id": "proj-two",
        "client_email": "sa-b@proj-two.iam.gserviceaccount.com",
        "private_key": pem
    });
    let concat_raw = format!("{}\n{}", single_a, single_b);
    let parsed = strmflow::gdrive::parse_service_account_jsons(&concat_raw)
        .expect("parse concatenated SA JSON objects");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].project_id, "proj-one");
    assert_eq!(
        parsed[1].client_email,
        "sa-b@proj-two.iam.gserviceaccount.com"
    );

    assert!(strmflow::gdrive::parse_service_account_jsons("   ").is_err());
    assert!(
        strmflow::gdrive::parse_service_account_jsons(r#"{"project_id":"missing_keys"}"#).is_err()
    );

    // 2. RS256 JWT signing verifies scope selection for read_only_lock true vs false.
    let sa_ro = make_sa_account(
        "sa_ro",
        &parsed[0].client_email,
        &parsed[0].project_id,
        &parsed[0].private_key,
        true,
    );
    let jwt_ro = strmflow::gdrive::sign_service_account_jwt(&sa_ro, 1_700_000_000)
        .expect("sign read-only SA JWT");
    let parts_ro: Vec<&str> = jwt_ro.split('.').collect();
    assert_eq!(parts_ro.len(), 3);
    let claims_ro: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts_ro[1]).unwrap()).unwrap();
    assert_eq!(claims_ro["iss"], "sa-a@proj-one.iam.gserviceaccount.com");
    assert_eq!(claims_ro["aud"], "https://oauth2.googleapis.com/token");
    assert_eq!(
        claims_ro["scope"],
        "https://www.googleapis.com/auth/drive.readonly"
    );
    assert_eq!(claims_ro["iat"], 1_700_000_000);
    assert_eq!(claims_ro["exp"], 1_700_003_600);

    let sa_rw = make_sa_account(
        "sa_rw",
        &parsed[1].client_email,
        &parsed[1].project_id,
        &parsed[1].private_key,
        false,
    );
    let jwt_rw = strmflow::gdrive::sign_service_account_jwt(&sa_rw, 1_700_000_000)
        .expect("sign read-write SA JWT");
    let claims_rw: Value = serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(jwt_rw.split('.').nth(1).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(claims_rw["scope"], "https://www.googleapis.com/auth/drive");

    // 3. Trusted token_uri allowlist validation & SA cache seed/invalidation.
    assert_eq!(
        validate_google_token_uri(""),
        Ok("https://oauth2.googleapis.com/token")
    );
    assert_eq!(
        validate_google_token_uri("https://accounts.google.com/o/oauth2/token"),
        Ok("https://accounts.google.com/o/oauth2/token")
    );
    assert!(validate_google_token_uri("http://127.0.0.1:9999/token").is_err());
    assert!(validate_google_token_uri("https://evil.example.com/token").is_err());

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let mut sa_untrusted = sa_ro;
    sa_untrusted.sa_token_uri = "http://127.0.0.1:9/token".to_string();

    // Seeded token is returned directly from cache without touching token_uri.
    hub.auth()
        .seed_access_token(&sa_untrusted.id, "seeded_sa_tok");
    let tok = hub
        .auth()
        .get_access_token(&sa_untrusted, false)
        .await
        .unwrap();
    assert_eq!(tok, "seeded_sa_tok");

    // After invalidation, SA refresh validates token_uri and fails locally without network I/O.
    hub.invalidate_account_cache(&sa_untrusted.id);
    let err = hub
        .auth()
        .get_access_token(&sa_untrusted, false)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Disallowed Service Account token_uri"),
        "expected untrusted token_uri error, got: {}",
        err
    );
}

// ============================================================================
// 2. Account pool scheduling, PoolErrorKind, 429/401 failover & health reset
// ============================================================================

#[test]
fn test_pool_error_classification_all_variants_and_precedence() {
    // AuthDead
    for msg in [
        "OAuth2 error: invalid_grant",
        "unauthorized_client: client disabled",
        "invalid_client",
        "token refresh failed (400 Bad Request)",
        "token refresh failed (401 Unauthorized)",
        "Google Drive API 返回错误 (HTTP 401)：Invalid Credentials",
        "OAuth2 令牌刷新失败 (HTTP 400)",
        "OAuth2 令牌刷新失败 (HTTP 401)",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error(msg),
            PoolErrorKind::AuthDead,
            "expected AuthDead for: {}",
            msg
        );
    }

    // DownloadQuota / DailyQuota / RateLimited take precedence over plain HTTP 403
    assert_eq!(
        strmflow::gdrive::classify_error(
            "下载云端文件失败 (HTTP 403)：The download quota for this file has been exceeded (downloadQuotaExceeded)"
        ),
        PoolErrorKind::DownloadQuota
    );
    assert_eq!(
        strmflow::gdrive::classify_error(
            "Google Drive API 返回错误 (HTTP 403)：Daily Limit Exceeded (dailyLimitExceeded)"
        ),
        PoolErrorKind::DailyQuota
    );
    for msg in [
        "下载云端文件失败 (HTTP 429)",
        "Google Drive API 返回错误 (HTTP 403)：User rate limit exceeded (userRateLimitExceeded)",
        "Google Drive API 返回错误 (HTTP 403)：rateLimitExceeded",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error(msg),
            PoolErrorKind::RateLimited,
            "expected RateLimited for: {}",
            msg
        );
    }

    // DriveDenied (read 403) vs NotFound (item-scoped read 404)
    for msg in [
        "Google Drive API 返回错误 (HTTP 403)：Forbidden",
        "insufficientFilePermissions",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error(msg),
            PoolErrorKind::DriveDenied,
            "expected DriveDenied on read for: {}",
            msg
        );
    }
    for msg in [
        "Google Drive API 返回错误 (HTTP 404)：File not found",
        "teamDriveFileNotFound",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error(msg),
            PoolErrorKind::NotFound,
            "expected NotFound on item-scoped read for: {}",
            msg
        );
        assert_eq!(
            strmflow::gdrive::classify_drive_scoped_error(msg),
            PoolErrorKind::DriveDenied,
            "expected DriveDenied on drive-scoped read for: {}",
            msg
        );
    }

    // WriteDenied vs non-poisoning 404 (write operations)
    for msg in [
        "Google Drive API 返回错误 (HTTP 403)：Forbidden",
        "上传元数据文件失败 (HTTP 403)：Forbidden",
        "insufficientFilePermissions",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error_for_op(msg, true),
            PoolErrorKind::WriteDenied,
            "expected WriteDenied on write for: {}",
            msg
        );
    }
    for msg in [
        "Google Drive API 返回错误 (HTTP 404)：File not found",
        "teamDriveFileNotFound",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error_for_op(msg, true),
            PoolErrorKind::Fatal,
            "expected write 404 not to classify as DriveDenied or WriteDenied: {}",
            msg
        );
    }

    // Transient
    for msg in [
        "Google Drive API 返回错误 (HTTP 500)",
        "Google Drive API 返回错误 (HTTP 502)",
        "Google Drive API 返回错误 (HTTP 503)",
        "Google Drive API 返回错误 (HTTP 504)",
        "operation timed out",
        "connection reset by peer",
        "broken pipe",
        "error sending request for url",
    ] {
        assert_eq!(
            strmflow::gdrive::classify_error(msg),
            PoolErrorKind::Transient,
            "expected Transient for: {}",
            msg
        );
    }

    // Fatal
    assert_eq!(
        strmflow::gdrive::classify_error("unexpected json schema mismatch"),
        PoolErrorKind::Fatal
    );
}

#[test]
fn test_pool_scheduling_strategies_inflight_guards_and_cooldown_fallback() {
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let mut disabled = make_oauth_account("a_disabled", false);
    disabled.enabled = false;
    let accts = [
        disabled,
        make_oauth_account("a1", true),
        make_oauth_account("a2", true),
        make_oauth_account("a3", false),
    ];
    let empty = HashSet::new();

    // Disabled accounts are always skipped; Failover picks first healthy eligible account.
    let p_fo = hub
        .pool()
        .select_from_pool(
            "pool_fo",
            PoolScheduleStrategy::Failover,
            &accts,
            "drv_1",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(p_fo.id, "a1");

    // require_write=true filters out read_only_lock=true accounts.
    let p_rw = hub
        .pool()
        .select_from_pool(
            "pool_fo",
            PoolScheduleStrategy::Failover,
            &accts,
            "drv_1",
            &empty,
            true,
        )
        .unwrap();
    assert_eq!(p_rw.id, "a3");

    // Excluding the only writable account returns None for require_write=true.
    let excl_a3: HashSet<String> = ["a3".to_string()].into_iter().collect();
    assert!(hub
        .pool()
        .select_from_pool(
            "pool_fo",
            PoolScheduleStrategy::Failover,
            &accts,
            "drv_1",
            &excl_a3,
            true,
        )
        .is_none());

    // RoundRobin cycles across a1 -> a2 -> a3 -> a1.
    let rr_seq: Vec<String> = (0..4)
        .map(|_| {
            hub.pool()
                .select_from_pool(
                    "pool_rr",
                    PoolScheduleStrategy::RoundRobin,
                    &accts,
                    "drv_1",
                    &empty,
                    false,
                )
                .unwrap()
                .id
        })
        .collect();
    assert_eq!(rr_seq, vec!["a1", "a2", "a3", "a1"]);

    // LeastInflight tracks AccountCallGuard RAII inflight count (including Drop on abort).
    {
        let g1 = hub.pool().begin_account_call("a1");
        let g2 = hub.pool().begin_account_call("a2");
        let picked = hub
            .pool()
            .select_from_pool(
                "pool_li",
                PoolScheduleStrategy::LeastInflight,
                &accts,
                "drv_1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(picked.id, "a3");

        let snaps = hub.pool().get_account_health_snapshots(&accts);
        let s1 = snaps.iter().find(|s| s.account_id == "a1").unwrap();
        let s_dis = snaps.iter().find(|s| s.account_id == "a_disabled").unwrap();
        assert_eq!(s1.inflight, 1);
        assert_eq!(s_dis.status, "disabled");

        g1.mark_success();
        // g2 is dropped without mark_success/mark_error -> inflight still decrements cleanly.
        drop(g2);
    }
    let snaps_after = hub.pool().get_account_health_snapshots(&accts);
    assert_eq!(
        snaps_after
            .iter()
            .find(|s| s.account_id == "a1")
            .unwrap()
            .inflight,
        0
    );
    assert_eq!(
        snaps_after
            .iter()
            .find(|s| s.account_id == "a2")
            .unwrap()
            .inflight,
        0
    );

    // When all eligible accounts are cooling down, select_from_pool must not bypass active cooldowns.
    hub.pool().record_pool_error(
        "a1",
        "drv_1",
        PoolErrorKind::DailyQuota,
        15,
        "dailyLimitExceeded",
    );
    hub.pool()
        .record_pool_error("a2", "drv_1", PoolErrorKind::RateLimited, 5, "HTTP 429");
    hub.pool().record_pool_error(
        "a3",
        "drv_1",
        PoolErrorKind::DailyQuota,
        15,
        "dailyLimitExceeded",
    );
    let selected = hub.pool().select_from_pool(
        "pool_cool",
        PoolScheduleStrategy::Failover,
        &accts,
        "drv_1",
        &empty,
        false,
    );
    assert!(
        selected.is_none(),
        "must not dispatch to a cooling account while all eligible accounts are in cooldown"
    );
}

type MockDownloadResponses = HashMap<(String, String), (StatusCode, Vec<u8>)>;

#[derive(Default)]
struct PooledDownloadMockState {
    /// Maps `(bearer_token, file_id)` -> `(StatusCode, body_bytes)`.
    responses: Mutex<MockDownloadResponses>,
    calls: Mutex<Vec<(String, String)>>,
}

async fn handle_mock_download(
    State(state): State<Arc<PooledDownloadMockState>>,
    AxumPath(file_id): AxumPath<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let tok = bearer_token(&headers).unwrap_or_default();
    state.calls.lock().push((tok.clone(), file_id.clone()));
    let entry = state.responses.lock().get(&(tok, file_id)).cloned();
    match entry {
        Some((status, body)) => (status, body),
        None => (StatusCode::OK, b"default_payload".to_vec()),
    }
}

#[tokio::test]
async fn test_pooled_http_429_401_drive_denied_quota_failover_and_health_reset() {
    let mock_state = Arc::new(PooledDownloadMockState::default());
    let app = Router::new()
        .route("/drive/v3/files/:id", get(handle_mock_download))
        .with_state(mock_state.clone());
    let (base_url, _server) = spawn_router(app).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    let acc1 = make_oauth_account("acc1", true);
    let acc2 = make_oauth_account("acc2", true);
    let acc3 = make_oauth_account("acc3", true);
    let pool = [acc1, acc2, acc3];

    hub.auth().seed_access_token("acc1", "tok_acc1");
    hub.auth().seed_access_token("acc2", "tok_acc2");
    hub.auth().seed_access_token("acc3", "tok_acc3");

    // Scenario A: 429 on acc1 triggers cooldown and rotates to acc2.
    {
        let mut resp = mock_state.responses.lock();
        resp.insert(
            ("tok_acc1".into(), "file_429".into()),
            (
                StatusCode::TOO_MANY_REQUESTS,
                br#"{"error":{"message":"Rate Limit Exceeded"}}"#.to_vec(),
            ),
        );
        resp.insert(
            ("tok_acc2".into(), "file_429".into()),
            (StatusCode::OK, b"ok_from_acc2".to_vec()),
        );
    }
    let data = hub
        .pool()
        .download_file_bytes_pooled(
            &pool,
            "pool_dl",
            PoolScheduleStrategy::Failover,
            10,
            "drv_a",
            "file_429",
        )
        .await
        .expect("should fail over from 429 acc1 to acc2");
    assert_eq!(data, b"ok_from_acc2");

    let snaps = hub.pool().get_account_health_snapshots(&pool);
    let s1 = snaps.iter().find(|s| s.account_id == "acc1").unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == "acc2").unwrap();
    assert_eq!(s1.status, "cooling");
    assert!(s1.cooldown_remaining_secs >= 1);
    assert_eq!(s1.total_errors, 1);
    assert_eq!(s2.status, "healthy");
    assert_eq!(s2.total_requests, 1);
    assert_eq!(s2.total_errors, 0);

    // Scenario B: 401 on acc2 marks acc2 as dead and rotates to acc3.
    {
        let mut resp = mock_state.responses.lock();
        resp.insert(
            ("tok_acc2".into(), "file_401".into()),
            (
                StatusCode::UNAUTHORIZED,
                br#"{"error":{"message":"Invalid Credentials"}}"#.to_vec(),
            ),
        );
        resp.insert(
            ("tok_acc3".into(), "file_401".into()),
            (StatusCode::OK, b"ok_from_acc3".to_vec()),
        );
    }
    let data2 = hub
        .pool()
        .download_file_bytes_pooled(
            &pool,
            "pool_dl",
            PoolScheduleStrategy::Failover,
            10,
            "drv_a",
            "file_401",
        )
        .await
        .expect("should fail over from 401 acc2 to acc3");
    assert_eq!(data2, b"ok_from_acc3");

    let snaps2 = hub.pool().get_account_health_snapshots(&pool);
    let s2_dead = snaps2.iter().find(|s| s.account_id == "acc2").unwrap();
    assert_eq!(s2_dead.status, "dead");
    assert!(s2_dead.dead_reason.is_some());

    // Scenario C: reset_accounts_health restores acc1 (cooling) and acc2 (dead) to healthy.
    hub.reset_accounts_health(&["acc1".to_string(), "acc2".to_string()]);
    hub.auth().seed_access_token("acc1", "tok_acc1");
    hub.auth().seed_access_token("acc2", "tok_acc2");
    let snaps_reset = hub.pool().get_account_health_snapshots(&pool);
    for id in ["acc1", "acc2"] {
        let s = snaps_reset.iter().find(|s| s.account_id == id).unwrap();
        assert_eq!(s.status, "healthy");
        assert_eq!(s.cooldown_remaining_secs, 0);
        assert!(s.dead_reason.is_none());
        assert_eq!(s.consecutive_failures, 0);
        assert!(s.denied_drives.is_empty());
    }

    // Scenario D: 404 DriveDenied isolates acc1 only on drv_a; acc1 stays eligible on drv_b.
    {
        let mut resp = mock_state.responses.lock();
        resp.insert(
            ("tok_acc1".into(), "file_404".into()),
            (
                StatusCode::NOT_FOUND,
                br#"{"error":{"message":"File not found"}}"#.to_vec(),
            ),
        );
        resp.insert(
            ("tok_acc2".into(), "file_404".into()),
            (StatusCode::OK, b"ok_after_404".to_vec()),
        );
    }
    let data3 = hub
        .pool()
        .download_file_bytes_pooled(
            &pool,
            "pool_dl",
            PoolScheduleStrategy::Failover,
            10,
            "drv_a",
            "file_404",
        )
        .await
        .expect("should fail over from 404 acc1 to acc2");
    assert_eq!(data3, b"ok_after_404");

    let s1_denied = hub
        .pool()
        .get_account_health_snapshots(&pool)
        .into_iter()
        .find(|s| s.account_id == "acc1")
        .unwrap();
    assert_eq!(s1_denied.denied_drives, vec!["drv_a".to_string()]);
    let empty = HashSet::new();
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_dl",
                PoolScheduleStrategy::Failover,
                &pool,
                "drv_a",
                &empty,
                false
            )
            .unwrap()
            .id,
        "acc2"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_dl",
                PoolScheduleStrategy::Failover,
                &pool,
                "drv_b",
                &empty,
                false
            )
            .unwrap()
            .id,
        "acc1"
    );

    // Scenario E: DownloadQuota confirmed by 2 accounts bails early without touching acc3.
    hub.reset_accounts_health(&["acc1".to_string(), "acc2".to_string(), "acc3".to_string()]);
    hub.auth().seed_access_token("acc1", "tok_acc1");
    hub.auth().seed_access_token("acc2", "tok_acc2");
    hub.auth().seed_access_token("acc3", "tok_acc3");
    mock_state.calls.lock().clear();
    {
        let mut resp = mock_state.responses.lock();
        let dq_body = br#"{"error":{"errors":[{"reason":"downloadQuotaExceeded"}],"message":"Download quota exceeded"}}"#.to_vec();
        resp.insert(
            ("tok_acc1".into(), "file_dq".into()),
            (StatusCode::FORBIDDEN, dq_body.clone()),
        );
        resp.insert(
            ("tok_acc2".into(), "file_dq".into()),
            (StatusCode::FORBIDDEN, dq_body),
        );
        resp.insert(
            ("tok_acc3".into(), "file_dq".into()),
            (StatusCode::OK, b"should_not_be_reached".to_vec()),
        );
    }
    let dq_err = hub
        .pool()
        .download_file_bytes_pooled(
            &pool,
            "pool_dq",
            PoolScheduleStrategy::Failover,
            10,
            "drv_dq",
            "file_dq",
        )
        .await
        .unwrap_err();
    assert!(
        dq_err.to_string().contains("2 个账号确认"),
        "expected 2-account confirmation early bail, got: {}",
        dq_err
    );
    let dq_calls = mock_state.calls.lock().clone();
    assert_eq!(
        dq_calls.len(),
        2,
        "must not try acc3 after 2 DownloadQuota hits"
    );
    assert!(!dq_calls.iter().any(|(tok, _)| tok == "tok_acc3"));
}

// ============================================================================
// 3. Sharded pull planning (TimeShard, PooledPullPlan, RampUpCalibrator) & JobControl
// ============================================================================

#[test]
fn test_time_shard_partitioning_bisection_and_stream_caps() {
    // 1. Half-open partition (-inf, t1), [t1, t2), ..., [t_{k-1}, +inf)
    let shards = strmflow::gdrive::build_time_shards(1_700_000_000, 1_700_400_000, 4);
    assert_eq!(shards.len(), 4);
    assert!(shards[0].start_ts.is_none() && shards[0].start_iso.is_none());
    for pair in shards.windows(2) {
        assert_eq!(pair[0].end_ts, pair[1].start_ts);
        assert_eq!(pair[0].end_iso, pair[1].start_iso);
    }
    assert!(shards[3].end_ts.is_none() && shards[3].end_iso.is_none());

    // Narrow span <= 60s collapses to single unbounded shard
    let narrow = strmflow::gdrive::build_time_shards(1_700_000_000, 1_700_000_060, 8);
    assert_eq!(narrow.len(), 1);
    assert!(narrow[0].start_ts.is_none() && narrow[0].end_ts.is_none());

    // 2. Dynamic work-stealing bisection
    let hot = TimeShard::new(Some(1_700_000_000), None, 0);
    let subs = strmflow::gdrive::split_time_shard_remaining(&hot, 1_600_000_000, 1_700_300_000, 3)
        .expect("should split hot shard into 3 pieces");
    assert_eq!(subs.len(), 3);
    // Returned newest-first: [b1, cursor+1), [b0, b1), [start, b0)
    assert_eq!(subs[0].end_ts, Some(1_700_300_001));
    assert_eq!(subs[0].start_ts, subs[1].end_ts);
    assert_eq!(subs[1].start_ts, subs[2].end_ts);
    assert_eq!(subs[2].start_ts, Some(1_700_000_000));
    assert!(subs.iter().all(|s| s.depth == 1));

    // Open-bottom shard preserves start_ts = None on bottommost sub-shard
    let open_bottom = TimeShard::new(None, Some(1_700_400_000), 0);
    let subs_open =
        strmflow::gdrive::split_time_shard_remaining(&open_bottom, 1_700_000_000, 1_700_200_000, 2)
            .expect("should split open-bottom shard");
    assert_eq!(subs_open.len(), 2);
    assert!(subs_open[1].start_ts.is_none());

    // Progress guard: cursor+1 >= orig_end refuses split
    let tight = TimeShard::new(Some(1_700_000_000), Some(1_700_100_000), 0);
    assert!(
        strmflow::gdrive::split_time_shard_remaining(&tight, 1_700_000_000, 1_700_099_999, 2)
            .is_none()
    );

    // Narrow remaining span (<= 120s) refuses split
    assert!(
        strmflow::gdrive::split_time_shard_remaining(&tight, 1_700_000_000, 1_700_000_119, 2)
            .is_none()
    );

    // Max depth guard (depth >= 16) refuses split
    let deep = TimeShard::new(Some(1_700_000_000), None, 16);
    assert!(
        strmflow::gdrive::split_time_shard_remaining(&deep, 1_700_000_000, 1_700_300_000, 2)
            .is_none()
    );

    // 3. Project counting & stream cap calculations
    let sa1 = make_sa_account(
        "s1",
        "a@proj-alpha.iam.gserviceaccount.com",
        "proj-alpha",
        "",
        true,
    );
    let sa2 = make_sa_account("s2", "b@proj-alpha.iam.gserviceaccount.com", "", "", true);
    let sa3 = make_sa_account(
        "s3",
        "c@proj-beta.iam.gserviceaccount.com",
        "proj-beta",
        "",
        true,
    );
    let mut sa_disabled = make_sa_account(
        "s4",
        "d@proj-gamma.iam.gserviceaccount.com",
        "proj-gamma",
        "",
        true,
    );
    sa_disabled.enabled = false;
    assert_eq!(count_distinct_projects(&[sa1, sa2, sa3, sa_disabled]), 2);

    assert_eq!(recommended_tree_stream_cap(1, 1), 16);
    assert_eq!(recommended_tree_stream_cap(50, 1), 200);
    assert_eq!(recommended_tree_stream_cap(100, 4), 512);
    assert_eq!(hard_tree_stream_cap(1), 36);
    assert_eq!(hard_tree_stream_cap(4), 512);
    assert_eq!(auto_meta_download_streams(1, 1, 0), 16);
    assert_eq!(auto_cloud_write_streams(1, 0), 4);
    assert_eq!(auto_cloud_write_streams(4, 0), 8);

    assert_eq!(strmflow::gdrive::recommended_workers_for_nodes(0), None);
    assert_eq!(
        strmflow::gdrive::recommended_workers_for_nodes(10_000),
        Some(8)
    );
    assert_eq!(
        strmflow::gdrive::recommended_workers_for_nodes(500_000),
        Some(120)
    );
    assert_eq!(
        strmflow::gdrive::recommended_workers_for_nodes(2_000_000),
        Some(200)
    );
}

#[test]
fn test_ramp_up_calibrator_scale_plateau_backoff_and_finalization() {
    // 1. Proportional ladder and clamping
    assert_eq!(RampUpCalibrator::next_ramp_step(2, 16), 4);
    assert_eq!(RampUpCalibrator::next_ramp_step(4, 16), 8);
    assert_eq!(RampUpCalibrator::next_ramp_step(8, 16), 12);
    assert_eq!(RampUpCalibrator::next_ramp_step(12, 16), 16);
    assert_eq!(RampUpCalibrator::next_ramp_step(16, 200), 32);
    assert_eq!(RampUpCalibrator::next_ramp_step(64, 200), 96);
    assert_eq!(RampUpCalibrator::next_ramp_step(144, 200), 200);

    // 2. Single-window stall recovers if next window achieves >= +8% gain; 2 consecutive stalls lock.
    let mut cal = RampUpCalibrator::new(20);
    assert_eq!(
        cal.evaluate_window(2_000, 5, 4.0, 0),
        RampDecision::ScaleUp(4)
    );
    assert_eq!(
        cal.evaluate_window(2_050, 5, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    // Recover from 1-window dip with strong gain
    assert_eq!(
        cal.evaluate_window(3_600, 9, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(cal.stalled_windows, 0);
    // Two flat windows confirm plateau and lock at best_workers (4)
    assert_eq!(
        cal.evaluate_window(3_650, 9, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(
        cal.evaluate_window(3_620, 9, 4.0, 0),
        RampDecision::PlateauLock(4)
    );
    assert!(cal.locked);
    assert_eq!(cal.finalize_calibration(50_000, 20.0), (4, true));

    // 3. Meaningful rate limit (>=3% or >=6 hits) backs off to prev_workers and locks.
    let mut cal_rl = RampUpCalibrator::new(20);
    assert_eq!(
        cal_rl.evaluate_window(2_000, 5, 4.0, 0),
        RampDecision::ScaleUp(4)
    );
    assert_eq!(
        cal_rl.evaluate_window(4_000, 10, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        cal_rl.evaluate_window(3_000, 8, 4.0, 1),
        RampDecision::BackoffAndLock(4)
    );
    assert_eq!(cal_rl.finalize_calibration(200_000, 15.0), (4, true));

    // Isolated <1% transient noise at high throughput does NOT lock.
    let mut cal_noise = RampUpCalibrator::new_with_start(16, 200);
    assert_eq!(
        cal_noise.evaluate_window(50_000, 100, 4.0, 1),
        RampDecision::ScaleUp(32)
    );
    assert!(!cal_noise.locked);

    // 4. Finalization semantics: fast drive (<= 8.5s) finalizes; slow mid-ramp (> 8.5s) leaves finalized=false.
    assert_eq!(cal_noise.finalize_calibration(25_000, 5.0), (32, true));
    assert_eq!(cal_noise.finalize_calibration(300_000, 14.0), (32, false));

    // max_avail == 1 starts pre-locked.
    let mut cal_one = RampUpCalibrator::new(1);
    assert!(cal_one.locked);
    assert_eq!(
        cal_one.evaluate_window(1_000, 2, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(cal_one.finalize_calibration(1_000, 12.0), (1, true));
}

#[derive(Clone)]
struct MockDriveFile {
    id: String,
    name: String,
    modified_ts: i64,
}

impl MockDriveFile {
    fn to_json(&self) -> Value {
        let iso = DateTime::from_timestamp(self.modified_ts, 0)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        json!({
            "id": self.id,
            "name": self.name,
            "parents": ["drv_sharded"],
            "mimeType": "video/x-matroska",
            "size": "1048576",
            "md5Checksum": format!("md5_{}", self.id),
            "modifiedTime": iso,
            "trashed": false
        })
    }
}

type ShardGate = (usize, Arc<Notify>, Arc<Notify>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum IncompleteSearchMode {
    Never,
    OnOrderedOnly,
    Always,
}

#[derive(Clone, Debug)]
struct ObservedFilesQuery {
    lo: Option<i64>,
    hi: Option<i64>,
    order_by: String,
    page_token: String,
}

struct BisectionGate {
    required_non_hot: usize,
    non_hot_served: AtomicUsize,
    ready: Notify,
}

impl BisectionGate {
    fn new(required_non_hot: usize) -> Self {
        Self {
            required_non_hot,
            non_hot_served: AtomicUsize::new(0),
            ready: Notify::new(),
        }
    }

    async fn wait_for_non_hot(&self) {
        loop {
            if self.non_hot_served.load(Ordering::SeqCst) >= self.required_non_hot {
                return;
            }
            let notified = self.ready.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.non_hot_served.load(Ordering::SeqCst) >= self.required_non_hot {
                return;
            }
            notified.await;
        }
    }

    fn mark_non_hot_served(&self) {
        if self.non_hot_served.fetch_add(1, Ordering::SeqCst) + 1 >= self.required_non_hot {
            self.ready.notify_waiters();
        }
    }
}

struct CalibrationGate {
    allow_before_scale_up: usize,
    scale_up_released: AtomicBool,
    scale_up_notify: Notify,
    allow_after_scale_up: AtomicUsize,
    backoff_released: AtomicBool,
    backoff_notify: Notify,
}

impl CalibrationGate {
    fn new(allow_before_scale_up: usize, allow_after_scale_up: usize) -> Self {
        Self {
            allow_before_scale_up,
            scale_up_released: AtomicBool::new(false),
            scale_up_notify: Notify::new(),
            allow_after_scale_up: AtomicUsize::new(allow_after_scale_up),
            backoff_released: AtomicBool::new(false),
            backoff_notify: Notify::new(),
        }
    }

    async fn wait_for_request<F: Fn() -> bool>(&self, shard_call: usize, is_rate_limited: F) {
        if shard_call <= self.allow_before_scale_up {
            return;
        }
        loop {
            if self.scale_up_released.load(Ordering::SeqCst) {
                break;
            }
            let notified = self.scale_up_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.scale_up_released.load(Ordering::SeqCst) {
                break;
            }
            notified.await;
        }
        if is_rate_limited() {
            return;
        }
        let mut rem = self.allow_after_scale_up.load(Ordering::SeqCst);
        let claimed_post_scale_permit = loop {
            if rem == 0 {
                break false;
            }
            match self.allow_after_scale_up.compare_exchange_weak(
                rem,
                rem - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break true,
                Err(cur) => rem = cur,
            }
        };
        if claimed_post_scale_permit {
            return;
        }
        loop {
            if self.backoff_released.load(Ordering::SeqCst) {
                return;
            }
            let notified = self.backoff_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.backoff_released.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    fn release_scale_up(&self) {
        self.scale_up_released.store(true, Ordering::SeqCst);
        self.scale_up_notify.notify_waiters();
    }

    fn release_backoff(&self) {
        self.backoff_released.store(true, Ordering::SeqCst);
        self.backoff_notify.notify_waiters();
    }
}

struct ShardedMockState {
    files: Vec<MockDriveFile>,
    /// If set, requests with this Bearer token on shard queries return 404 (to test failover).
    fail_token_on_shard: Mutex<Option<String>>,
    /// Bearer tokens that return HTTP 429 rateLimitExceeded on `/files` shard queries.
    rate_limit_tokens: Mutex<HashSet<String>>,
    shard_queries_seen: AtomicUsize,
    ordered_queries_seen: AtomicUsize,
    unordered_queries_seen: AtomicUsize,
    /// Optional gate triggered on the N-th shard query (1-indexed).
    shard_gate: Mutex<Option<ShardGate>>,
    /// Optional gate holding the oldest open-bottom shard until sibling shards are served.
    bisection_gate: Option<Arc<BisectionGate>>,
    /// Optional two-phase gate for deterministic live calibration rate-limit tests.
    calibration_gate: Option<Arc<CalibrationGate>>,
    /// When set, paginates `/files` responses into slices of this size via `nextPageToken`.
    page_size_override: Option<usize>,
    /// When true, returns ascending `modifiedTime` even when `modifiedTime desc` is requested.
    non_monotonic_order: bool,
    /// When true, appends `files[0]` on bounded shard queries to exercise deduplication.
    inject_cross_shard_dup: bool,
    incomplete_search_mode: IncompleteSearchMode,
    /// Optional per-token error responses for `/drive/v3/changes/startPageToken`.
    start_token_errors: Mutex<HashMap<String, (StatusCode, Value)>>,
    start_token_calls: Mutex<Vec<String>>,
    fail_first_page_http_400: AtomicBool,
    fail_after_first_page_http_400: AtomicBool,
    observed_queries: Mutex<Vec<ObservedFilesQuery>>,
}

impl ShardedMockState {
    fn new(files: Vec<MockDriveFile>) -> Self {
        Self {
            files,
            fail_token_on_shard: Mutex::new(None),
            rate_limit_tokens: Mutex::new(HashSet::new()),
            shard_queries_seen: AtomicUsize::new(0),
            ordered_queries_seen: AtomicUsize::new(0),
            unordered_queries_seen: AtomicUsize::new(0),
            shard_gate: Mutex::new(None),
            bisection_gate: None,
            calibration_gate: None,
            page_size_override: None,
            non_monotonic_order: false,
            inject_cross_shard_dup: false,
            incomplete_search_mode: IncompleteSearchMode::Never,
            start_token_errors: Mutex::new(HashMap::new()),
            start_token_calls: Mutex::new(Vec::new()),
            fail_first_page_http_400: AtomicBool::new(false),
            fail_after_first_page_http_400: AtomicBool::new(false),
            observed_queries: Mutex::new(Vec::new()),
        }
    }
}

fn parse_q_bound(q: &str, marker: &str) -> Option<i64> {
    let idx = q.find(marker)?;
    let rest = &q[idx + marker.len()..];
    let end = rest.find('\'')?;
    DateTime::parse_from_rfc3339(&rest[..end])
        .ok()
        .map(|d| d.timestamp())
}

async fn handle_sharded_start_token(
    State(state): State<Arc<ShardedMockState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let tok = bearer_token(&headers).unwrap_or_default();
    state.start_token_calls.lock().push(tok.clone());
    if let Some((status, payload)) = state.start_token_errors.lock().get(&tok).cloned() {
        return (status, Json(payload));
    }
    (
        StatusCode::OK,
        Json(json!({ "startPageToken": "tok_sharded_42" })),
    )
}

async fn handle_sharded_files(
    State(state): State<Arc<ShardedMockState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let page_size = query.get("pageSize").map(String::as_str).unwrap_or("");
    let order_by = query.get("orderBy").map(String::as_str).unwrap_or("");

    // Min/max modifiedTime probes used by init_sharded_pull_shards
    if page_size == "1" && order_by == "modifiedTime asc" {
        let min_f = state.files.iter().min_by_key(|f| f.modified_ts).unwrap();
        return (StatusCode::OK, Json(json!({ "files": [min_f.to_json()] })));
    }
    if page_size == "1" && order_by == "modifiedTime desc" {
        let max_f = state.files.iter().max_by_key(|f| f.modified_ts).unwrap();
        return (StatusCode::OK, Json(json!({ "files": [max_f.to_json()] })));
    }

    let q = query.get("q").cloned().unwrap_or_default();
    let page_token = query.get("pageToken").cloned().unwrap_or_default();
    let tok = bearer_token(&headers).unwrap_or_default();
    let lo = parse_q_bound(&q, "modifiedTime >= '");
    let hi = parse_q_bound(&q, "modifiedTime < '");

    let shard_call = state.shard_queries_seen.fetch_add(1, Ordering::SeqCst) + 1;
    if order_by.is_empty() {
        state.unordered_queries_seen.fetch_add(1, Ordering::SeqCst);
    } else {
        state.ordered_queries_seen.fetch_add(1, Ordering::SeqCst);
    }
    state.observed_queries.lock().push(ObservedFilesQuery {
        lo,
        hi,
        order_by: order_by.to_string(),
        page_token: page_token.clone(),
    });

    // Optional gate for deterministic cancellation test
    let gate = {
        let mut guard = state.shard_gate.lock();
        if guard.as_ref().is_some_and(|(n, _, _)| *n == shard_call) {
            guard.take().map(|(_, a, p)| (a, p))
        } else {
            None
        }
    };
    if let Some((arrived, proceed)) = gate {
        arrived.notify_one();
        proceed.notified().await;
    }

    if let Some(ref bg) = state.bisection_gate {
        if page_token.is_empty() {
            if lo.is_none() && hi.is_some() {
                bg.wait_for_non_hot().await;
            } else {
                bg.mark_non_hot_served();
            }
        }
    }

    if page_token.is_empty() && state.fail_first_page_http_400.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "code": 400, "message": "Invalid query syntax" } })),
        );
    }
    if !page_token.is_empty() && state.fail_after_first_page_http_400.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "error": { "code": 400, "message": "Invalid Value: expired pageToken" } }),
            ),
        );
    }

    if let Some(ref cg) = state.calibration_gate {
        cg.wait_for_request(shard_call, || state.rate_limit_tokens.lock().contains(&tok))
            .await;
    }

    if state.rate_limit_tokens.lock().contains(&tok) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": { "code": 429, "message": "rateLimitExceeded" } })),
        );
    }

    // Optional 404 failover injection on a specific account token
    if let Some(fail_tok) = state.fail_token_on_shard.lock().as_ref() {
        if *fail_tok == tok {
            return (
                StatusCode::NOT_FOUND,
                Json(
                    json!({ "error": { "code": 404, "message": "Drive not accessible for account" } }),
                ),
            );
        }
    }

    match state.incomplete_search_mode {
        IncompleteSearchMode::Always => {
            return (
                StatusCode::OK,
                Json(json!({ "incompleteSearch": true, "files": [] })),
            );
        }
        IncompleteSearchMode::OnOrderedOnly if !order_by.is_empty() => {
            return (
                StatusCode::OK,
                Json(json!({ "incompleteSearch": true, "files": [] })),
            );
        }
        _ => {}
    }

    let mut filtered: Vec<&MockDriveFile> = state
        .files
        .iter()
        .filter(|f| {
            let ge_ok = lo.is_none_or(|l| f.modified_ts >= l);
            let lt_ok = hi.is_none_or(|h| f.modified_ts < h);
            ge_ok && lt_ok
        })
        .collect();

    if order_by == "modifiedTime desc" {
        if state.non_monotonic_order {
            filtered.sort_by(|a, b| {
                a.modified_ts
                    .cmp(&b.modified_ts)
                    .then_with(|| a.id.cmp(&b.id))
            });
        } else {
            filtered.sort_by(|a, b| {
                b.modified_ts
                    .cmp(&a.modified_ts)
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
    }

    let mut matched: Vec<Value> = filtered.into_iter().map(MockDriveFile::to_json).collect();

    // Inject an intentional duplicate across shards to verify deduplication in ShardedPullRuntime.
    if state.inject_cross_shard_dup && (lo.is_some() || hi.is_some()) {
        if let Some(first) = state.files.first() {
            matched.push(first.to_json());
        }
    }

    if let Some(ps) = state.page_size_override {
        let ps = ps.max(1);
        let offset = page_token
            .strip_prefix("pg_")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let start = offset.min(matched.len());
        let end = (start + ps).min(matched.len());
        let page_files = matched[start..end].to_vec();
        if end < matched.len() {
            return (
                StatusCode::OK,
                Json(json!({
                    "incompleteSearch": false,
                    "nextPageToken": format!("pg_{}", end),
                    "files": page_files
                })),
            );
        }
        return (
            StatusCode::OK,
            Json(json!({ "incompleteSearch": false, "files": page_files })),
        );
    }

    (
        StatusCode::OK,
        Json(json!({ "incompleteSearch": false, "files": matched })),
    )
}

async fn spawn_sharded_mock(state: Arc<ShardedMockState>) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(handle_sharded_start_token),
        )
        .route("/drive/v3/files", get(handle_sharded_files))
        .with_state(state);
    spawn_router(app).await
}

fn assert_exact_node_set(nodes: &[strmflow::models::CloudNode], expected: &[MockDriveFile]) {
    assert_eq!(
        nodes.len(),
        expected.len(),
        "node count mismatch: got {}, expected {}",
        nodes.len(),
        expected.len()
    );
    let ids: HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), expected.len(), "duplicate node IDs detected");
    for file in expected {
        assert!(ids.contains(file.id.as_str()), "missing node {}", file.id);
    }
}

#[tokio::test]
async fn test_sharded_pooled_pull_end_to_end_with_failover_dedup_and_fallback() {
    let files: Vec<MockDriveFile> = (0..12)
        .map(|i| MockDriveFile {
            id: format!("vid_{:02}", i),
            name: format!("Movie_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 36_000,
        })
        .collect();

    let mut mock_state = ShardedMockState::new(files.clone());
    *mock_state.fail_token_on_shard.lock() = Some("tok_acc1".to_string());
    mock_state.inject_cross_shard_dup = true;
    let state = Arc::new(mock_state);

    let (base_url, _server) = spawn_sharded_mock(state.clone()).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    let acc1 = make_oauth_account("acc1", true);
    let acc2 = make_oauth_account("acc2", true);
    hub.auth().seed_access_token("acc1", "tok_acc1");
    hub.auth().seed_access_token("acc2", "tok_acc2");

    let progress_calls = Arc::new(AtomicUsize::new(0));
    let progress_clone = progress_calls.clone();

    let plan = PooledPullPlan {
        fixed_workers: 3,
        max_streams: 4,
        calibrate: false,
    };

    let result = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc1,
            &[acc1.clone(), acc2.clone()],
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_sharded".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan,
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: move |_p, _n, _w, _cal| {
                    progress_clone.fetch_add(1, Ordering::Relaxed);
                },
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("sharded pooled pull should succeed via failover")
        .expect("pull should not be cancelled");

    assert_eq!(result.start_token, "tok_sharded_42");
    assert_eq!(result.used_workers, 3);
    assert!(result.calibrated_workers.is_none());
    assert!(result.calibration_finalized);
    assert!(progress_calls.load(Ordering::Relaxed) >= 1);
    assert!(
        state.shard_queries_seen.load(Ordering::SeqCst) >= 6,
        "expected >= 6 shard queries for 3 fixed workers"
    );

    // Every file must be present exactly once despite intentional cross-shard duplicate injection.
    assert_eq!(result.nodes.len(), files.len());
    let ids: HashSet<String> = result.nodes.iter().map(|n| n.id.clone()).collect();
    for f in &files {
        assert!(ids.contains(&f.id), "missing node {}", f.id);
    }

    // acc1 was marked denied for drv_sharded after 404, while acc2 succeeded.
    let snaps = hub
        .pool()
        .get_account_health_snapshots(&[acc1, acc2.clone()]);
    let s1 = snaps.iter().find(|s| s.account_id == "acc1").unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == "acc2").unwrap();
    assert!(s1.denied_drives.contains(&"drv_sharded".to_string()));
    assert_eq!(s2.status, "healthy");
    assert!(s2.total_requests >= 6);

    // Personal My Drive (is_team_drive = false) falls back cleanly to single-stream mode.
    *state.fail_token_on_shard.lock() = None;
    let fallback_res = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc2,
            std::slice::from_ref(&acc2),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_personal".to_string(),
                drive_id: "root".to_string(),
                is_team_drive: false,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 4,
                    max_streams: 8,
                    calibrate: true,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("personal My Drive fallback should succeed")
        .expect("fallback pull should not be cancelled");
    assert_eq!(fallback_res.used_workers, 1);
    assert_eq!(fallback_res.calibrated_workers, Some(1));
    assert_eq!(fallback_res.nodes.len(), files.len());
}

#[tokio::test]
async fn test_job_control_pause_resume_and_sharded_pull_cancellation_propagation() {
    // 1. Multi-level hierarchy propagation (parent -> child -> grandchild) and late-linked child.
    let parent = Arc::new(JobControl::new());
    let child = Arc::new(JobControl::new());
    let grandchild = Arc::new(JobControl::new());
    parent.link_child(&child);
    child.link_child(&grandchild);

    // Pause / resume semantics
    child.pause();
    assert!(child.is_paused());
    let child_for_wait = child.clone();
    let wait_task = tokio::spawn(async move { child_for_wait.wait_if_paused_or_cancelled().await });
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert!(!wait_task.is_finished(), "paused task must stay parked");
    child.resume();
    let cancelled_after_resume = tokio::time::timeout(Duration::from_secs(2), wait_task)
        .await
        .expect("resume should unpark waiter promptly")
        .unwrap();
    assert!(!cancelled_after_resume);
    assert!(!child.is_paused());

    // Cancel while paused unparks with `true` and clears paused flag; propagates to grandchild.
    grandchild.pause();
    let gc_for_wait = grandchild.clone();
    let gc_wait_task = tokio::spawn(async move { gc_for_wait.wait_if_paused_or_cancelled().await });
    tokio::time::sleep(Duration::from_millis(25)).await;
    parent.cancel();
    let gc_cancelled = tokio::time::timeout(Duration::from_secs(2), gc_wait_task)
        .await
        .expect("parent cancel should unpark paused grandchild promptly")
        .unwrap();
    assert!(gc_cancelled);
    assert!(parent.is_cancelled());
    assert!(child.is_cancelled());
    assert!(grandchild.is_cancelled());
    assert!(!grandchild.is_paused());

    // Late child linked to an already-cancelled parent is cancelled immediately.
    let late_child = Arc::new(JobControl::new());
    parent.link_child(&late_child);
    assert!(late_child.is_cancelled());

    // 2. End-to-end cancellation propagation into pull_full_drive_tree_pooled via parent JobControl.
    let files: Vec<MockDriveFile> = (0..8)
        .map(|i| MockDriveFile {
            id: format!("c_vid_{:02}", i),
            name: format!("Cancel_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 50_000,
        })
        .collect();

    let arrived = Arc::new(Notify::new());
    let proceed = Arc::new(Notify::new());
    let mock_state = ShardedMockState::new(files);
    *mock_state.shard_gate.lock() = Some((1, arrived.clone(), proceed.clone()));
    let state = Arc::new(mock_state);

    let (base_url, _server) = spawn_sharded_mock(state).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    let acc = make_oauth_account("acc_cancel", true);
    hub.auth().seed_access_token("acc_cancel", "tok_cancel");

    let pull_parent = Arc::new(JobControl::new());
    let pull_child = Arc::new(JobControl::new());
    pull_parent.link_child(&pull_child);

    let pull_child_c = pull_child.clone();
    let pull_handle = tokio::spawn(async move {
        hub.tree()
            .pull_full_drive_tree_pooled(
                &acc,
                std::slice::from_ref(&acc),
                strmflow::gdrive::ShardedPullConfig {
                    pool_key: "pool_cancel".to_string(),
                    drive_id: "drv_sharded".to_string(),
                    is_team_drive: true,
                    strategy: PoolScheduleStrategy::Failover,
                    plan: PooledPullPlan {
                        fixed_workers: 2,
                        max_streams: 4,
                        calibrate: false,
                    },
                    cooldown_base_secs: 10,
                    control: Some(pull_child_c),
                },
                strmflow::gdrive::ShardedPullCallbacks {
                    on_progress: |_, _, _, _| {},
                    on_calibration_log: |_| {},
                },
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("first shard request should arrive at mock server");

    // Cancel the parent JobControl while the shard HTTP request is in flight.
    pull_parent.cancel();
    assert!(pull_child.is_cancelled());

    let outcome = tokio::time::timeout(Duration::from_secs(5), pull_handle)
        .await
        .expect("sharded pull should abort promptly upon parent cancellation")
        .expect("pull task should not panic")
        .expect("cancelled sharded pull returns Ok(None)");
    assert!(
        outcome.is_none(),
        "cancelled pull_full_drive_tree_pooled must return Ok(None)"
    );
    proceed.notify_one();
}

#[tokio::test]
async fn test_sharded_incomplete_search_unordered_retry_and_hard_fail() {
    let files: Vec<MockDriveFile> = (0..12)
        .map(|i| MockDriveFile {
            id: format!("inc_vid_{:02}", i),
            name: format!("Incomplete_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 20_000,
        })
        .collect();

    // Ordered pass returns incompleteSearch=true, unordered retry succeeds losslessly.
    let mut retry_state = ShardedMockState::new(files.clone());
    retry_state.page_size_override = Some(2);
    retry_state.incomplete_search_mode = IncompleteSearchMode::OnOrderedOnly;
    let retry_state = Arc::new(retry_state);
    let (retry_url, _retry_srv) = spawn_sharded_mock(retry_state.clone()).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &retry_url, &retry_url).unwrap();
    let acc = make_oauth_account("acc_inc_retry", true);
    hub.auth().seed_access_token(&acc.id, "tok_inc_retry");

    let res = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc,
            std::slice::from_ref(&acc),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_inc_retry".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("unordered retry after ordered incompleteSearch should succeed")
        .expect("pull should not be cancelled");

    assert_exact_node_set(&res.nodes, &files);
    assert!(
        retry_state.ordered_queries_seen.load(Ordering::SeqCst) >= 4,
        "expected ordered passes before unordered fallback"
    );
    assert!(
        retry_state.unordered_queries_seen.load(Ordering::SeqCst) >= 4,
        "expected unordered retry passes without orderBy"
    );
    assert!(
        retry_state
            .observed_queries
            .lock()
            .iter()
            .any(|q| q.order_by.is_empty()),
        "retry must omit orderBy parameter"
    );

    // Second incompleteSearch=true on the unordered retry must fail hard.
    let mut hard_fail_state = ShardedMockState::new(files);
    hard_fail_state.incomplete_search_mode = IncompleteSearchMode::Always;
    let hard_fail_state = Arc::new(hard_fail_state);
    let (fail_url, _fail_srv) = spawn_sharded_mock(hard_fail_state.clone()).await;

    let fail_hub = GoogleDriveHub::new_with_base_urls("", 500.0, &fail_url, &fail_url).unwrap();
    let fail_acc = make_oauth_account("acc_inc_fail", true);
    fail_hub
        .auth()
        .seed_access_token(&fail_acc.id, "tok_inc_fail");

    let err = fail_hub
        .tree()
        .pull_full_drive_tree_pooled(
            &fail_acc,
            std::slice::from_ref(&fail_acc),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_inc_fail".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect_err("second incompleteSearch=true on unordered pass must fail hard");

    assert!(
        err.to_string().contains("incompleteSearch=true"),
        "expected incompleteSearch=true error, got: {}",
        err
    );
    assert!(hard_fail_state.ordered_queries_seen.load(Ordering::SeqCst) >= 1);
    assert!(
        hard_fail_state
            .unordered_queries_seen
            .load(Ordering::SeqCst)
            >= 1
    );
}

fn build_skewed_bisection_files() -> Vec<MockDriveFile> {
    let mut files: Vec<MockDriveFile> = (0..20)
        .map(|i| MockDriveFile {
            id: format!("hot_{:02}", i),
            name: format!("Hot_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 5_000,
        })
        .collect();
    files.push(MockDriveFile {
        id: "sparse_mid1".to_string(),
        name: "Sparse_1.mkv".to_string(),
        modified_ts: 1_700_150_000,
    });
    files.push(MockDriveFile {
        id: "sparse_mid2".to_string(),
        name: "Sparse_2.mkv".to_string(),
        modified_ts: 1_700_250_000,
    });
    files.push(MockDriveFile {
        id: "sparse_top".to_string(),
        name: "Sparse_Top.mkv".to_string(),
        modified_ts: 1_700_400_000,
    });
    files
}

#[tokio::test]
async fn test_sharded_dynamic_bisection_and_non_monotonic_suppression() {
    let files = build_skewed_bisection_files();

    // Monotonic descending pages split the remaining hot shard once sibling shards finish.
    let mut split_state = ShardedMockState::new(files.clone());
    split_state.page_size_override = Some(3);
    split_state.bisection_gate = Some(Arc::new(BisectionGate::new(3)));
    let split_state = Arc::new(split_state);
    let (split_url, _split_srv) = spawn_sharded_mock(split_state.clone()).await;

    let split_hub = GoogleDriveHub::new_with_base_urls("", 500.0, &split_url, &split_url).unwrap();
    let acc_split = make_oauth_account("acc_split", true);
    split_hub
        .auth()
        .seed_access_token(&acc_split.id, "tok_split");

    let split_res = split_hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc_split,
            std::slice::from_ref(&acc_split),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_split".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("dynamic bisection pull should succeed")
        .expect("pull should not be cancelled");

    assert_exact_node_set(&split_res.nodes, &files);
    let split_bounds: HashSet<(Option<i64>, Option<i64>)> = split_state
        .observed_queries
        .lock()
        .iter()
        .map(|q| (q.lo, q.hi))
        .collect();
    assert!(
        split_bounds.len() >= 6,
        "expected >= 6 distinct shard bounds after dynamic bisection (4 initial + >= 2 sub-shards), got {:?}",
        split_bounds
    );
    assert!(
        split_bounds
            .iter()
            .any(|(_, hi)| hi.is_some_and(|h| h < 1_700_100_000)),
        "expected bisected sub-shard upper bound below original hot-shard ceiling"
    );

    // Out-of-order modifiedTime disables splitting and completes via normal pagination.
    let mut non_mono_state = ShardedMockState::new(files.clone());
    non_mono_state.page_size_override = Some(3);
    non_mono_state.non_monotonic_order = true;
    non_mono_state.bisection_gate = Some(Arc::new(BisectionGate::new(3)));
    let non_mono_state = Arc::new(non_mono_state);
    let (nm_url, _nm_srv) = spawn_sharded_mock(non_mono_state.clone()).await;

    let nm_hub = GoogleDriveHub::new_with_base_urls("", 500.0, &nm_url, &nm_url).unwrap();
    let acc_nm = make_oauth_account("acc_non_mono", true);
    nm_hub.auth().seed_access_token(&acc_nm.id, "tok_non_mono");

    let nm_res = nm_hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc_nm,
            std::slice::from_ref(&acc_nm),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_non_mono".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("non-monotonic sharded pull should succeed via normal pagination")
        .expect("pull should not be cancelled");

    assert_exact_node_set(&nm_res.nodes, &files);
    let nm_bounds: HashSet<(Option<i64>, Option<i64>)> = non_mono_state
        .observed_queries
        .lock()
        .iter()
        .map(|q| (q.lo, q.hi))
        .collect();
    assert_eq!(
        nm_bounds.len(),
        4,
        "non-monotonic modifiedTime must suppress bisection and keep only the 4 initial shards, got {:?}",
        nm_bounds
    );
    assert!(
        non_mono_state
            .observed_queries
            .lock()
            .iter()
            .any(|q| q.page_token == "pg_15"),
        "hot shard should finish via full nextPageToken pagination when splitting is suppressed"
    );
}

#[tokio::test]
async fn test_shared_drive_live_calibration_scale_up_plateau_lock_and_scale_down() {
    let files: Vec<MockDriveFile> = (0..72)
        .map(|i| MockDriveFile {
            id: format!("cal_pl_{:03}", i),
            name: format!("CalPlateau_{:03}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 10_000,
        })
        .collect();

    let mut mock_state = ShardedMockState::new(files.clone());
    mock_state.page_size_override = Some(2);
    let state = Arc::new(mock_state);
    let (base_url, _server) = spawn_sharded_mock(state).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 15.0, &base_url, &base_url).unwrap();
    assert_eq!(hub.tree().calibration_interval(), Duration::from_secs(4));
    hub.tree().set_calibration_interval(Duration::ZERO);
    assert_eq!(hub.tree().calibration_interval(), Duration::from_millis(10));
    hub.tree()
        .set_calibration_interval(Duration::from_millis(120));
    assert_eq!(
        hub.tree().calibration_interval(),
        Duration::from_millis(120)
    );

    let mut acc = make_oauth_account("acc_cal_plateau", true);
    acc.qps_limit = None;
    hub.auth().seed_access_token(&acc.id, "tok_cal_plateau");

    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let logs_cb = logs.clone();
    let hub_for_log = hub.clone();

    let observed_progress = Arc::new(Mutex::new(Vec::<(usize, bool)>::new()));
    let progress_cb = observed_progress.clone();

    let res = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc,
            std::slice::from_ref(&acc),
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_cal_plateau".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 8,
                    calibrate: true,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: move |_p, _n, target_w, calibrating| {
                    progress_cb.lock().push((target_w, calibrating));
                },
                on_calibration_log: move |msg: String| {
                    if msg.contains("吞吐已达平台甜点") {
                        let _ = hub_for_log.reconfigure("", 500.0, false, &[]);
                    }
                    logs_cb.lock().push(msg);
                },
            },
        )
        .await
        .expect("live calibration pull should succeed")
        .expect("pull should not be cancelled");

    assert_exact_node_set(&res.nodes, &files);
    assert_eq!(res.calibrated_workers, Some(2));
    assert!(res.calibration_finalized);
    assert_eq!(res.used_workers, 2);

    let captured_logs = logs.lock().clone();
    assert!(
        captured_logs.iter().any(|l| l.contains("实时扩容至 4 流")),
        "expected ScaleUp(4) calibration log, got: {:?}",
        captured_logs
    );
    assert!(
        captured_logs
            .iter()
            .any(|l| l.contains("吞吐已达平台甜点") && l.contains("锁定最优流数：2 流")),
        "expected PlateauLock(2) calibration log, got: {:?}",
        captured_logs
    );

    let progress = observed_progress.lock().clone();
    let saw_scaled_up = progress.iter().any(|&(w, cal)| w == 4 && cal);
    let saw_scaled_down = progress.iter().any(|&(w, cal)| w == 2 && !cal);
    assert!(
        saw_scaled_up,
        "expected progress callback to observe target_workers=4 while calibrating"
    );
    assert!(
        saw_scaled_down,
        "expected progress callback to observe target_workers=2 after PlateauLock scale-down"
    );
}

#[tokio::test]
async fn test_shared_drive_live_calibration_rate_limit_backoff_and_lock() {
    let files: Vec<MockDriveFile> = (0..80)
        .map(|i| MockDriveFile {
            id: format!("cal_rl_{:03}", i),
            name: format!("CalRateLimit_{:03}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 10_000,
        })
        .collect();

    let cal_gate = Arc::new(CalibrationGate::new(2, 1));
    let mut mock_state = ShardedMockState::new(files.clone());
    mock_state.page_size_override = Some(2);
    mock_state.calibration_gate = Some(cal_gate.clone());
    let state = Arc::new(mock_state);
    let (base_url, _server) = spawn_sharded_mock(state.clone()).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    hub.tree()
        .set_calibration_interval(Duration::from_millis(120));
    hub.set_retry_backoff_ms(0);

    let mut acc1 = make_oauth_account("acc_cal_rl_1", true);
    let mut acc2 = make_oauth_account("acc_cal_rl_2", true);
    acc1.qps_limit = Some(500.0);
    acc2.qps_limit = Some(500.0);
    hub.auth().seed_access_token(&acc1.id, "tok_cal_rl_1");
    hub.auth().seed_access_token(&acc2.id, "tok_cal_rl_2");

    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let logs_cb = logs.clone();
    let state_for_log = state.clone();
    let gate_for_log = cal_gate.clone();

    let observed_progress = Arc::new(Mutex::new(Vec::<(usize, bool)>::new()));
    let progress_cb = observed_progress.clone();

    let res = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc1,
            &[acc1.clone(), acc2.clone()],
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_cal_rl".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::RoundRobin,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 8,
                    calibrate: true,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: move |_p, _n, target_w, calibrating| {
                    progress_cb.lock().push((target_w, calibrating));
                },
                on_calibration_log: move |msg: String| {
                    if msg.contains("实时扩容至 4 流") {
                        state_for_log
                            .rate_limit_tokens
                            .lock()
                            .insert("tok_cal_rl_1".to_string());
                        gate_for_log.release_scale_up();
                    } else if msg.contains("触发限流") {
                        gate_for_log.release_backoff();
                    }
                    logs_cb.lock().push(msg);
                },
            },
        )
        .await
        .expect("live calibration pull with HTTP 429 failover should succeed")
        .expect("pull should not be cancelled");

    assert_exact_node_set(&res.nodes, &files);
    assert_eq!(res.calibrated_workers, Some(2));
    assert!(res.calibration_finalized);
    assert_eq!(res.used_workers, 2);

    let captured_logs = logs.lock().clone();
    assert!(
        captured_logs.iter().any(|l| l.contains("实时扩容至 4 流")),
        "expected ScaleUp(4) log before rate-limit backoff, got: {:?}",
        captured_logs
    );
    assert!(
        captured_logs
            .iter()
            .any(|l| l.contains("触发限流") && l.contains("锁定最优流数：2 流")),
        "expected BackoffAndLock(2) log on HTTP 429, got: {:?}",
        captured_logs
    );

    let progress = observed_progress.lock().clone();
    assert!(
        progress.iter().any(|&(w, cal)| w == 4 && cal),
        "expected progress callback to observe target_workers=4 while calibrating"
    );
    assert!(
        progress.iter().any(|&(w, cal)| w == 2 && !cal),
        "expected progress callback to observe target_workers=2 after BackoffAndLock scale-down"
    );

    let snaps = hub.pool().get_account_health_snapshots(&[acc1, acc2]);
    let s1 = snaps
        .iter()
        .find(|s| s.account_id == "acc_cal_rl_1")
        .unwrap();
    let s2 = snaps
        .iter()
        .find(|s| s.account_id == "acc_cal_rl_2")
        .unwrap();
    assert!(
        s1.total_errors >= 1,
        "expected HTTP 429 error recorded on acc_cal_rl_1"
    );
    assert_eq!(
        s1.status, "cooling",
        "rate-limited account should enter cooling state"
    );
    assert_eq!(s2.status, "healthy");
    assert!(s2.total_requests >= 1);
}

#[tokio::test]
async fn test_probe_start_page_token_pooled_failover_primary_fallback_and_terminal_error() {
    let files: Vec<MockDriveFile> = (0..8)
        .map(|i| MockDriveFile {
            id: format!("tok_vid_{:02}", i),
            name: format!("Token_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 30_000,
        })
        .collect();

    // Pool failover: acc1 fails startPageToken with 404, acc2 succeeds.
    let failover_state = Arc::new(ShardedMockState::new(files.clone()));
    failover_state.start_token_errors.lock().insert(
        "tok_p1".to_string(),
        (
            StatusCode::NOT_FOUND,
            json!({ "error": { "code": 404, "message": "Drive not accessible" } }),
        ),
    );
    let (failover_url, _failover_srv) = spawn_sharded_mock(failover_state.clone()).await;

    let hub1 = GoogleDriveHub::new_with_base_urls("", 500.0, &failover_url, &failover_url).unwrap();
    let p1 = make_oauth_account("probe_acc1", true);
    let p2 = make_oauth_account("probe_acc2", true);
    hub1.auth().seed_access_token(&p1.id, "tok_p1");
    hub1.auth().seed_access_token(&p2.id, "tok_p2");

    let res1 = hub1
        .tree()
        .pull_full_drive_tree_pooled(
            &p1,
            &[p1.clone(), p2.clone()],
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_probe_failover".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("startPageToken probe should fail over to healthy pool account")
        .expect("pull should not be cancelled");

    assert_eq!(res1.start_token, "tok_sharded_42");
    assert_exact_node_set(&res1.nodes, &files);
    assert_eq!(
        *failover_state.start_token_calls.lock(),
        vec!["tok_p1".to_string(), "tok_p2".to_string()]
    );
    let snaps1 = hub1
        .pool()
        .get_account_health_snapshots(&[p1.clone(), p2.clone()]);
    let snap_p1 = snaps1
        .iter()
        .find(|s| s.account_id == "probe_acc1")
        .unwrap();
    let snap_p2 = snaps1
        .iter()
        .find(|s| s.account_id == "probe_acc2")
        .unwrap();
    assert!(snap_p1.total_errors >= 1);
    assert!(snap_p1.denied_drives.contains(&"drv_sharded".to_string()));
    assert_eq!(snap_p2.status, "healthy");

    // Primary fallback: all pool accounts fail startPageToken, distinct primary_acc succeeds.
    let primary_state = Arc::new(ShardedMockState::new(files.clone()));
    primary_state.start_token_errors.lock().insert(
        "tok_pool_a".to_string(),
        (
            StatusCode::NOT_FOUND,
            json!({ "error": { "code": 404, "message": "Drive not accessible" } }),
        ),
    );
    primary_state.start_token_errors.lock().insert(
        "tok_pool_b".to_string(),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "Invalid startPageToken request" } }),
        ),
    );
    let (primary_url, _primary_srv) = spawn_sharded_mock(primary_state.clone()).await;

    let hub2 = GoogleDriveHub::new_with_base_urls("", 500.0, &primary_url, &primary_url).unwrap();
    let primary_acc = make_oauth_account("probe_primary", true);
    let pool_a = make_oauth_account("probe_pool_a", true);
    let pool_b = make_oauth_account("probe_pool_b", true);
    hub2.auth()
        .seed_access_token(&primary_acc.id, "tok_primary");
    hub2.auth().seed_access_token(&pool_a.id, "tok_pool_a");
    hub2.auth().seed_access_token(&pool_b.id, "tok_pool_b");

    let res2 = hub2
        .tree()
        .pull_full_drive_tree_pooled(
            &primary_acc,
            &[pool_a.clone(), pool_b.clone()],
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_probe_primary_fallback".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("startPageToken probe should fall back to primary_acc")
        .expect("pull should not be cancelled");

    assert_eq!(res2.start_token, "tok_sharded_42");
    assert_exact_node_set(&res2.nodes, &files);
    assert_eq!(
        *primary_state.start_token_calls.lock(),
        vec![
            "tok_pool_a".to_string(),
            "tok_pool_b".to_string(),
            "tok_primary".to_string()
        ]
    );
    let snaps2 = hub2.pool().get_account_health_snapshots(&[pool_a, pool_b]);
    let snap_a = snaps2
        .iter()
        .find(|s| s.account_id == "probe_pool_a")
        .unwrap();
    let snap_b = snaps2
        .iter()
        .find(|s| s.account_id == "probe_pool_b")
        .unwrap();
    assert!(snap_a.total_errors >= 1);
    assert!(snap_a.denied_drives.contains(&"drv_sharded".to_string()));
    assert!(snap_b.total_errors >= 1);

    // Terminal failure: every pool account and primary_acc fail startPageToken.
    let terminal_state = Arc::new(ShardedMockState::new(files));
    for tok in ["tok_term_1", "tok_term_2", "tok_term_primary"] {
        terminal_state.start_token_errors.lock().insert(
            tok.to_string(),
            (
                StatusCode::FORBIDDEN,
                json!({ "error": { "code": 403, "message": "insufficientFilePermissions" } }),
            ),
        );
    }
    let (term_url, _term_srv) = spawn_sharded_mock(terminal_state.clone()).await;

    let hub3 = GoogleDriveHub::new_with_base_urls("", 500.0, &term_url, &term_url).unwrap();
    let t_primary = make_oauth_account("term_primary", true);
    let t1 = make_oauth_account("term_acc1", true);
    let t2 = make_oauth_account("term_acc2", true);
    hub3.auth()
        .seed_access_token(&t_primary.id, "tok_term_primary");
    hub3.auth().seed_access_token(&t1.id, "tok_term_1");
    hub3.auth().seed_access_token(&t2.id, "tok_term_2");

    let term_err = hub3
        .tree()
        .pull_full_drive_tree_pooled(
            &t_primary,
            &[t1.clone(), t2.clone()],
            strmflow::gdrive::ShardedPullConfig {
                pool_key: "pool_probe_terminal".to_string(),
                drive_id: "drv_sharded".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 10,
                control: None,
            },
            strmflow::gdrive::ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect_err("terminal startPageToken failure across all accounts must propagate error");

    assert!(
        term_err.to_string().contains("403"),
        "expected HTTP 403 error propagation, got: {}",
        term_err
    );
    assert_eq!(
        *terminal_state.start_token_calls.lock(),
        vec![
            "tok_term_1".to_string(),
            "tok_term_2".to_string(),
            "tok_term_primary".to_string()
        ]
    );
    let snaps3 = hub3.pool().get_account_health_snapshots(&[t1, t2]);
    for snap in &snaps3 {
        assert!(snap.total_errors >= 1);
        assert!(snap.denied_drives.contains(&"drv_sharded".to_string()));
    }
}

#[tokio::test]
async fn test_pull_full_drive_tree_controlled_expired_cursor_translation_vs_page_one_error() {
    let files: Vec<MockDriveFile> = (0..6)
        .map(|i| MockDriveFile {
            id: format!("ctrl_vid_{:02}", i),
            name: format!("Controlled_{:02}.mkv", i),
            modified_ts: 1_700_000_000 + (i as i64) * 10_000,
        })
        .collect();

    let mut mock_state = ShardedMockState::new(files.clone());
    mock_state.page_size_override = Some(2);
    let state = Arc::new(mock_state);
    let (base_url, _server) = spawn_sharded_mock(state.clone()).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    let acc = make_oauth_account("acc_ctrl", true);
    hub.auth().seed_access_token(&acc.id, "tok_ctrl");

    // Mid-pagination HTTP 400 after page one translates to the expired-cursor error message.
    state
        .fail_after_first_page_http_400
        .store(true, Ordering::SeqCst);
    let mut mid_pages = 0usize;
    let mid_err = hub
        .tree()
        .pull_full_drive_tree_controlled(&acc, "drv_sharded", true, None, |p, _n| {
            mid_pages = p;
        })
        .await
        .expect_err("mid-pagination HTTP 400 should fail");

    assert_eq!(mid_pages, 1, "page one must complete before page two fails");
    let mid_msg = mid_err.to_string();
    assert!(
        mid_msg.contains("分页游标已过期"),
        "expected expired-cursor translation on page > 1, got: {}",
        mid_msg
    );
    assert!(
        mid_msg.contains("HTTP 400") || mid_msg.contains("pageToken"),
        "translated error should retain underlying cause, got: {}",
        mid_msg
    );

    // Page-one HTTP 400 propagates the raw error without expired-cursor translation.
    state
        .fail_after_first_page_http_400
        .store(false, Ordering::SeqCst);
    state.fail_first_page_http_400.store(true, Ordering::SeqCst);
    let mut first_pages = 0usize;
    let first_err = hub
        .tree()
        .pull_full_drive_tree_controlled(&acc, "drv_sharded", true, None, |p, _n| {
            first_pages = p;
        })
        .await
        .expect_err("page-one HTTP 400 should fail");

    assert_eq!(first_pages, 0);
    let first_msg = first_err.to_string();
    assert!(
        !first_msg.contains("分页游标已过期"),
        "page-one HTTP 400 must not be translated as expired cursor, got: {}",
        first_msg
    );
    assert!(
        first_msg.contains("HTTP 400") && first_msg.contains("Invalid query syntax"),
        "expected raw HTTP 400 error propagation on page one, got: {}",
        first_msg
    );

    // Clearing fault flags completes multi-page single-stream pull losslessly.
    state
        .fail_first_page_http_400
        .store(false, Ordering::SeqCst);
    let (start_tok, nodes) = hub
        .tree()
        .pull_full_drive_tree_controlled(&acc, "drv_sharded", true, None, |_, _| {})
        .await
        .expect("healthy multi-page controlled pull should succeed")
        .expect("pull should not be cancelled");
    assert_eq!(start_tok, "tok_sharded_42");
    assert_exact_node_set(&nodes, &files);
}

#[tokio::test]
async fn test_pooled_write_403_404_isolation_and_ttl_auto_recovery() {
    use axum::routing::post;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;
    use strmflow::gdrive::PoolCallCtx;

    struct MixedPoolMockState {
        viewer_write_status: Mutex<StatusCode>,
        viewer_write_restored: AtomicBool,
    }

    async fn handle_get_file(
        AxumPath(_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_token(&headers).unwrap_or_default();
        (StatusCode::OK, format!("read-ok-{}", tok).into_bytes())
    }

    async fn handle_patch_file(
        State(state): State<Arc<MixedPoolMockState>>,
        AxumPath(id): AxumPath<String>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_token(&headers).unwrap_or_default();
        if tok == "tok_viewer" && !state.viewer_write_restored.load(Ordering::SeqCst) {
            let status = *state.viewer_write_status.lock();
            let body = if status == StatusCode::FORBIDDEN {
                json!({"error": {"code": 403, "message": "insufficientFilePermissions"}})
            } else {
                json!({"error": {"code": 404, "message": "File not found"}})
            };
            return (status, body.to_string());
        }
        (
            StatusCode::OK,
            json!({"id": id, "trashed": true}).to_string(),
        )
    }

    async fn handle_post_file(
        State(state): State<Arc<MixedPoolMockState>>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_token(&headers).unwrap_or_default();
        if tok == "tok_viewer" && !state.viewer_write_restored.load(Ordering::SeqCst) {
            let status = *state.viewer_write_status.lock();
            let body = if status == StatusCode::FORBIDDEN {
                json!({"error": {"code": 403, "message": "Forbidden"}})
            } else {
                json!({"error": {"code": 404, "message": "File not found"}})
            };
            return (status, body.to_string());
        }
        (
            StatusCode::OK,
            json!({
                "id": "folder_ok",
                "name": "Created",
                "parents": ["p0"],
                "mimeType": "application/vnd.google-apps.folder"
            })
            .to_string(),
        )
    }

    let state = Arc::new(MixedPoolMockState {
        viewer_write_status: Mutex::new(StatusCode::FORBIDDEN),
        viewer_write_restored: AtomicBool::new(false),
    });
    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            get(handle_get_file).patch(handle_patch_file),
        )
        .route("/drive/v3/files", post(handle_post_file))
        .with_state(state.clone());
    let (base_url, _server) = spawn_router(app).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    hub.pool().set_drive_denial_ttl(Duration::from_millis(35));

    let viewer = make_oauth_account("acc_viewer", false);
    let writer = make_oauth_account("acc_writer", false);
    let pool = [viewer.clone(), writer.clone()];
    let empty = HashSet::new();
    hub.auth().seed_access_token(&viewer.id, "tok_viewer");
    hub.auth().seed_access_token(&writer.id, "tok_writer");

    // Write 403 fails over to writer, blocks viewer for writes on d1, and keeps viewer eligible for reads.
    let ctx = PoolCallCtx {
        candidates: &pool,
        pool_key: "pool_mixed",
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 10,
    };
    hub.pool()
        .rename_file_pooled(ctx, "d1", "f1", "renamed.mkv")
        .await
        .expect("write 403 on viewer should fail over to writer");

    let snaps = hub.pool().get_account_health_snapshots(&pool);
    let viewer_snap = snaps.iter().find(|s| s.account_id == "acc_viewer").unwrap();
    assert!(
        viewer_snap.denied_drives.is_empty(),
        "write 403 must leave AccountHealthSnapshot::denied_drives empty"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_mixed",
                PoolScheduleStrategy::Failover,
                &pool,
                "d1",
                &empty,
                false
            )
            .unwrap()
            .id,
        "acc_viewer"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_mixed",
                PoolScheduleStrategy::Failover,
                &pool,
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "acc_writer"
    );

    let dl = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&viewer),
            "pool_mixed_dl",
            PoolScheduleStrategy::Failover,
            10,
            "d1",
            "f1",
        )
        .await
        .expect("viewer must still succeed on download_file_bytes_pooled after write 403");
    assert_eq!(dl, b"read-ok-tok_viewer");

    // After TTL expires, viewer becomes eligible for writes again without reset_accounts_health.
    tokio::time::sleep(Duration::from_millis(55)).await;
    state.viewer_write_restored.store(true, Ordering::SeqCst);
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_mixed",
                PoolScheduleStrategy::Failover,
                &pool,
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "acc_viewer"
    );
    hub.pool()
        .create_folder_pooled(
            strmflow::gdrive::PoolCallCtx {
                candidates: std::slice::from_ref(&viewer),
                pool_key: "pool_mixed",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
            },
            "d1",
            "p0",
            "Recovered",
        )
        .await
        .expect("viewer write should succeed after TTL expiry and permission restoration");

    // Write 404 must not poison either read or write eligibility on d1.
    state.viewer_write_restored.store(false, Ordering::SeqCst);
    *state.viewer_write_status.lock() = StatusCode::NOT_FOUND;
    hub.pool()
        .trash_file_pooled(
            std::slice::from_ref(&viewer),
            "pool_mixed",
            PoolScheduleStrategy::Failover,
            10,
            "d1",
            "missing_file",
        )
        .await
        .expect_err("write 404 should propagate error");

    let snap_after_404 = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&viewer))
        .pop()
        .unwrap();
    assert!(snap_after_404.denied_drives.is_empty());
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_mixed",
                PoolScheduleStrategy::Failover,
                std::slice::from_ref(&viewer),
                "d1",
                &empty,
                false
            )
            .unwrap()
            .id,
        "acc_viewer"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "pool_mixed",
                PoolScheduleStrategy::Failover,
                std::slice::from_ref(&viewer),
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "acc_viewer"
    );
}
