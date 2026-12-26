use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn test_login_rate_limiter_per_ip_backoff_and_reset() {
    let mut limiter = LoginRateLimiter::with_limits(LoginRateLimits {
        per_ip_window: Duration::from_secs(300),
        per_ip_max_failures: 3,
        base_lockout_secs: 15,
        max_lockout_secs: 120,
        global_window: Duration::from_secs(60),
        global_max_failures: 50,
        global_lockout_secs: 30,
        max_entries: 16,
        prune_interval: Duration::from_secs(60),
    });
    let base = Instant::now();
    let ip_a = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
    let ip_b = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 11));

    // First two failures do not trigger lockout.
    assert_eq!(limiter.check_throttled(ip_a, base), None);
    limiter.record_failure(ip_a, base);
    assert_eq!(limiter.check_throttled(ip_a, base), None);
    limiter.record_failure(ip_a, base + Duration::from_secs(1));
    assert_eq!(
        limiter.check_throttled(ip_a, base + Duration::from_secs(1)),
        None
    );

    // 3rd failure triggers 15s lockout.
    let t_lock = base + Duration::from_secs(2);
    limiter.record_failure(ip_a, t_lock);
    assert_eq!(limiter.check_throttled(ip_a, t_lock), Some(15));
    assert_eq!(
        limiter.check_throttled(ip_a, t_lock + Duration::from_millis(9_500)),
        Some(6)
    );
    // Other IP is unaffected.
    assert_eq!(limiter.check_throttled(ip_b, t_lock), None);

    // After 15s lockout expires, a 4th failure within the sliding window doubles lockout to 30s.
    let t_after_first = t_lock + Duration::from_secs(15);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
    limiter.record_failure(ip_a, t_after_first);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), Some(30));

    // Recording a failure for ip_b, then success for ip_a only clears ip_a.
    limiter.record_failure(ip_b, t_after_first);
    limiter.record_success(ip_a);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
    assert!(limiter.per_ip.contains_key(&ip_b));
}

#[test]
fn test_login_rate_limiter_caps_exponential_backoff_and_isolates_ipv6() {
    let mut limiter = LoginRateLimiter::with_limits(LoginRateLimits {
        per_ip_window: Duration::from_secs(600),
        per_ip_max_failures: 2,
        base_lockout_secs: 10,
        max_lockout_secs: 35,
        global_window: Duration::from_secs(600),
        global_max_failures: 100,
        global_lockout_secs: 60,
        max_entries: 16,
        prune_interval: Duration::from_secs(60),
    });
    let base = Instant::now();
    let v6_a: IpAddr = "2001:db8::1".parse().unwrap();
    let v6_b: IpAddr = "2001:db8::2".parse().unwrap();

    // Repeated failures double lockout (10s -> 20s -> capped at 35s) without exceeding max_lockout_secs.
    limiter.record_failure(v6_a, base);
    limiter.record_failure(v6_a, base + Duration::from_secs(1));
    assert_eq!(
        limiter.check_throttled(v6_a, base + Duration::from_secs(1)),
        Some(10)
    );
    assert_eq!(
        limiter.check_throttled(v6_b, base + Duration::from_secs(1)),
        None
    );

    let t2 = base + Duration::from_secs(12);
    limiter.record_failure(v6_a, t2);
    assert_eq!(limiter.check_throttled(v6_a, t2), Some(20));

    let t3 = t2 + Duration::from_secs(21);
    limiter.record_failure(v6_a, t3);
    assert_eq!(limiter.check_throttled(v6_a, t3), Some(35));

    let t4 = t3 + Duration::from_secs(36);
    limiter.record_failure(v6_a, t4);
    assert_eq!(limiter.check_throttled(v6_a, t4), Some(35));

    // Success clears active IPv6 lockout while keeping another IPv6 peer's state untouched.
    limiter.record_failure(v6_b, t4);
    limiter.record_success(v6_a);
    assert_eq!(limiter.check_throttled(v6_a, t4), None);
    assert!(limiter.per_ip.contains_key(&v6_b));
}

#[test]
fn test_login_rate_limiter_global_limit_and_memory_bounds() {
    let mut limiter = LoginRateLimiter::with_limits(LoginRateLimits {
        per_ip_window: Duration::from_secs(30),
        per_ip_max_failures: 5,
        base_lockout_secs: 15,
        max_lockout_secs: 120,
        global_window: Duration::from_secs(60),
        global_max_failures: 4,
        global_lockout_secs: 25,
        max_entries: 3,
        prune_interval: Duration::from_secs(10),
    });
    let base = Instant::now();

    // Distributed failures across 6 distinct IPs must respect max_entries = 3 and trigger global lockout at 4.
    for idx in 1..=6u8 {
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, idx));
        limiter.record_failure(ip, base + Duration::from_millis(u64::from(idx) * 10));
        assert!(
            limiter.per_ip.len() <= 3,
            "per_ip map exceeded max_entries cap: {}",
            limiter.per_ip.len()
        );
    }

    let unseen_ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 99));
    let wait = limiter.check_throttled(unseen_ip, base + Duration::from_secs(1));
    assert!(
        wait.is_some_and(|secs| (24..=25).contains(&secs)),
        "expected global lockout Retry-After near 25s, got {:?}",
        wait
    );

    // Advancing past both per-IP window, global window, and prune interval clears all expired entries.
    let t_expired = base + Duration::from_secs(65);
    assert_eq!(limiter.check_throttled(unseen_ip, t_expired), None);
    assert!(limiter.per_ip.is_empty());
    assert!(limiter.global_failures.is_empty());
}

#[tokio::test]
async fn test_auth_login_rate_limit_429_retry_after_and_ignores_xff() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("RateLimitSecret-001!");
    cfg.auth.api_token = "rate-limit-token-001".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let peer_a = SocketAddr::from(([203, 0, 113, 10], 40000));
    for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            // Spoof a different X-Forwarded-For on every attempt; must be ignored.
            .header("x-forwarded-for", format!("10.0.0.{}", attempt + 1))
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer_a));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "attempt {} should return 401 before lockout",
            attempt + 1
        );
    }

    // Next attempt from the same peer IP (even with a new X-Forwarded-For) must be rejected with 429 + Retry-After.
    let mut throttled_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "10.0.0.250")
        .body(Body::from(
            r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
        ))
        .unwrap();
    throttled_req.extensions_mut().insert(ConnectInfo(peer_a));
    let throttled_resp = app.clone().oneshot(throttled_req).await.unwrap();
    assert_eq!(throttled_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after: u64 = throttled_resp
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .expect("429 response must include numeric Retry-After header");
    assert!(retry_after >= 1);

    // A different peer IP is not blocked by peer_a's per-IP lockout.
    let peer_b = SocketAddr::from(([198, 51, 100, 20], 40001));
    let mut other_ip_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
        ))
        .unwrap();
    other_ip_req.extensions_mut().insert(ConnectInfo(peer_b));
    let other_resp = app.clone().oneshot(other_ip_req).await.unwrap();
    assert_eq!(other_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_auth_login_valid_login_resets_failure_counter() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("ResetCounterSecret-002!");
    cfg.auth.api_token = "reset-counter-token-002".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let peer = SocketAddr::from(([203, 0, 113, 11], 41000));
    // Fail (max - 1) times -> still allowed to authenticate.
    for _ in 0..(LOGIN_PER_IP_MAX_FAILURES - 1) {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Valid login succeeds and resets the peer's failure counter.
    let mut ok_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"ResetCounterSecret-002!"}"#,
        ))
        .unwrap();
    ok_req.extensions_mut().insert(ConnectInfo(peer));
    let ok_resp = app.clone().oneshot(ok_req).await.unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    assert!(ok_resp.headers().contains_key(header::SET_COOKIE));

    // Peer gets a fresh window of failures before hitting 429.
    for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "post-reset failure {} should return 401",
            attempt + 1
        );
    }

    let mut locked_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
        .unwrap();
    locked_req.extensions_mut().insert(ConnectInfo(peer));
    let locked_resp = app.clone().oneshot(locked_req).await.unwrap();
    assert_eq!(locked_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked_resp.headers().contains_key(header::RETRY_AFTER));
}

#[tokio::test]
async fn test_auth_login_saturated_concurrency_returns_429_without_blocking() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("SemaphoreSecret-003!");
    cfg.auth.api_token = "semaphore-token-003".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let sem = Arc::clone(&state.login_verify_semaphore);
    let app = build_router(state);

    // Saturate all login verification permits.
    let held_permits = sem
        .acquire_many_owned(LOGIN_VERIFY_CONCURRENCY as u32)
        .await
        .expect("acquire all login_verify_semaphore permits");

    let peer = SocketAddr::from(([203, 0, 113, 12], 42000));
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
        ))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));

    let resp = tokio::time::timeout(Duration::from_secs(2), app.clone().oneshot(req))
        .await
        .expect("saturated login must return 429 immediately without blocking")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        resp.headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
        Some("1")
    );

    // Releasing permits allows login to proceed normally.
    drop(held_permits);
    let mut retry_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
        ))
        .unwrap();
    retry_req.extensions_mut().insert(ConnectInfo(peer));
    let retry_resp = app.oneshot(retry_req).await.unwrap();
    assert_eq!(retry_resp.status(), StatusCode::OK);
}
