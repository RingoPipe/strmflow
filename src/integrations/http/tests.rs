use super::*;
use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode},
    routing::get,
    Router,
};
use chrono::{TimeZone, Utc};
use futures::stream;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::sync::watch;

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn spawn_router(app: Router) -> (String, AbortOnDrop) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    (format!("http://{}", addr), handle)
}

#[test]
fn url_and_timeout_helpers_handle_boundaries() {
    assert_eq!(
        normalize_base_url("  https://a.test///  "),
        "https://a.test"
    );
    assert_eq!(normalize_base_url("///"), "");
    assert_eq!(normalize_base_url("   "), "");

    assert_eq!(
        join_url("https://a.test///", "///api/v1?x=1"),
        "https://a.test/api/v1?x=1"
    );
    assert_eq!(join_url("https://a.test", "   "), "https://a.test/");

    assert_eq!(clamp_timeout_secs(0, 5, 120), Duration::from_secs(5));
    assert_eq!(clamp_timeout_secs(30, 5, 120), Duration::from_secs(30));
    assert_eq!(clamp_timeout_secs(999, 5, 120), Duration::from_secs(120));
}

#[test]
fn attach_custom_headers_trims_and_skips_blank_keys() {
    let client = reqwest::Client::new();
    let mut headers = HashMap::new();
    headers.insert("  X-Custom  ".to_string(), "  val-1  ".to_string());
    headers.insert("   ".to_string(), "ignored".to_string());
    headers.insert(String::new(), "also-ignored".to_string());

    let req = attach_custom_headers(client.get("http://127.0.0.1/test"), &headers)
        .build()
        .unwrap();
    assert_eq!(req.headers().get("x-custom").unwrap(), "val-1");
    assert_eq!(req.headers().len(), 1);
}

#[tokio::test]
async fn cancel_signal_responds_to_job_control_and_shutdown() {
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let disp = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let ctrl = Arc::new(JobControl::new());

    let mut sig = CancelSignal::from_dispatcher(&disp, Some(ctrl.as_ref()));
    assert!(!sig.is_cancelled());
    assert!(sig.sleep_cancellable(Duration::ZERO).await);

    let ctrl_bg = Arc::clone(&ctrl);
    tokio::spawn(async move {
        tokio::task::yield_now().await;
        ctrl_bg.cancel();
    });
    assert!(!sig.sleep_cancellable(Duration::from_secs(5)).await);
    assert!(sig.is_cancelled());
    assert!(!sig.sleep_cancellable(Duration::ZERO).await);

    let mut sig_shutdown = CancelSignal::from_dispatcher(&disp, None);
    let tx_bg = shutdown_tx.clone();
    tokio::spawn(async move {
        tokio::task::yield_now().await;
        let _ = tx_bg.send(true);
    });
    assert!(!sig_shutdown.sleep_cancellable(Duration::from_secs(5)).await);
    assert!(sig_shutdown.is_cancelled());
}

#[test]
fn retry_policy_backoff_and_retry_after_edge_cases() {
    assert_eq!(RetryPolicy::no_retry().max_attempts, 1);
    assert_eq!(RetryPolicy::outbound_default().max_attempts, 3);
    assert_eq!(
        ResiliencePolicy::rclone_default().breaker.failure_threshold,
        3
    );
    assert_eq!(ResiliencePolicy::moviepilot_retry().retry.max_attempts, 3);
    assert_eq!(
        ResiliencePolicy::moviepilot_fallback().retry.max_attempts,
        1
    );

    assert!(is_retryable_status(StatusCode::TOO_MANY_REQUESTS));
    assert!(is_retryable_status(StatusCode::INTERNAL_SERVER_ERROR));
    assert!(is_retryable_status(StatusCode::SERVICE_UNAVAILABLE));
    assert!(!is_retryable_status(StatusCode::OK));
    assert!(!is_retryable_status(StatusCode::MOVED_PERMANENTLY));
    assert!(!is_retryable_status(StatusCode::BAD_REQUEST));
    assert!(!is_retryable_status(StatusCode::FORBIDDEN));
    assert!(!is_retryable_status(StatusCode::REQUEST_TIMEOUT));

    assert_eq!(
        compute_backoff_delay(RetryPolicy::no_retry(), 1),
        Duration::ZERO
    );
    let policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(100),
        max_delay: Duration::from_millis(500),
        max_retry_after: Duration::from_secs(5),
    };
    for attempt in [0usize, 1, 2, 10, 100] {
        let d = compute_backoff_delay(policy, attempt);
        assert!(
            d <= policy.max_delay,
            "attempt {} delay {:?} exceeded max",
            attempt,
            d
        );
    }

    let now = Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap();
    let empty_headers = HeaderMap::new();
    assert_eq!(parse_retry_after(&empty_headers, now), None);

    for bad in ["", "   ", "-5", "not-a-date"] {
        let mut h = HeaderMap::new();
        h.insert(
            reqwest::header::RETRY_AFTER,
            HeaderValue::from_str(bad).unwrap(),
        );
        assert_eq!(
            parse_retry_after(&h, now),
            None,
            "expected None for {:?}",
            bad
        );
    }

    let mut non_utf8 = HeaderMap::new();
    non_utf8.insert(
        reqwest::header::RETRY_AFTER,
        HeaderValue::from_bytes(&[0xFF, 0xFE]).unwrap(),
    );
    assert_eq!(parse_retry_after(&non_utf8, now), None);
}

#[test]
fn integration_outcome_as_str_and_body_error_classification() {
    assert_eq!(IntegrationOutcome::Success.as_str(), "success");
    assert_eq!(IntegrationOutcome::Http4xx.as_str(), "http_4xx");
    assert_eq!(IntegrationOutcome::Http5xx.as_str(), "http_5xx");
    assert_eq!(IntegrationOutcome::Timeout.as_str(), "timeout");
    assert_eq!(IntegrationOutcome::Network.as_str(), "network");
    assert_eq!(IntegrationOutcome::AppError.as_str(), "app_error");
    assert_eq!(IntegrationOutcome::PolicyBlocked.as_str(), "policy_blocked");
    assert_eq!(IntegrationOutcome::Aborted.as_str(), "aborted");

    let app_err = anyhow::anyhow!("invalid json payload");
    assert_eq!(
        outcome_for_body_error(&app_err),
        IntegrationOutcome::AppError
    );
}

#[tokio::test]
async fn response_helpers_handle_zero_cap_chunked_overflow_and_invalid_utf8() {
    let app = Router::new()
        .route(
            "/chunked-json",
            get(|| async {
                let chunks: Vec<Result<Vec<u8>, std::io::Error>> = vec![
                    Ok(b"{\"a\":\"".to_vec()),
                    Ok(vec![b'x'; 128]),
                    Ok(b"\"}".to_vec()),
                ];
                Body::from_stream(stream::iter(chunks))
            }),
        )
        .route(
            "/invalid-utf8",
            get(|| async { vec![b'o', b'k', 0xFF, b'!'] }),
        )
        .route("/bad-json", get(|| async { (StatusCode::OK, "{broken") }));
    let (base, _srv) = spawn_router(app).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let resp_zero = client
        .get(format!("{}/invalid-utf8", base))
        .send()
        .await
        .unwrap();
    assert_eq!(read_bounded_text(resp_zero, 0).await.unwrap(), "");

    let resp_utf8 = client
        .get(format!("{}/invalid-utf8", base))
        .send()
        .await
        .unwrap();
    let lossy = read_bounded_text(resp_utf8, 16).await.unwrap();
    assert!(lossy.starts_with("ok") && lossy.contains('\u{FFFD}'));

    let resp_chunked_over = client
        .get(format!("{}/chunked-json", base))
        .send()
        .await
        .unwrap();
    let err = read_bounded_json::<serde_json::Value>(resp_chunked_over, 64)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("exceeds 64 byte limit"));

    let resp_chunked_ok = client
        .get(format!("{}/chunked-json", base))
        .send()
        .await
        .unwrap();
    let val = read_bounded_json::<serde_json::Value>(resp_chunked_ok, 256)
        .await
        .unwrap();
    assert_eq!(val["a"].as_str().unwrap().len(), 128);

    let resp_bad = client
        .get(format!("{}/bad-json", base))
        .send()
        .await
        .unwrap();
    assert!(read_bounded_json::<serde_json::Value>(resp_bad, 128)
        .await
        .is_err());

    let resp_drain = client
        .get(format!("{}/chunked-json", base))
        .send()
        .await
        .unwrap();
    drain_and_discard(resp_drain, 32).await;
}

#[tokio::test]
async fn send_measured_deferred_defers_mount_probe_3xx_but_not_other_targets() {
    let app = Router::new()
        .route(
            "/redirect",
            get(|| async { (StatusCode::FOUND, [(axum::http::header::LOCATION, "/ok")]) }),
        )
        .route("/err404", get(|| async { StatusCode::NOT_FOUND }));
    let (base, _srv) = spawn_router(app).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    let (_, mount_pending) = send_measured_deferred(
        IntegrationTarget::MountProbe,
        client.get(format!("{}/redirect", base)),
    )
    .await
    .unwrap();
    assert!(mount_pending.is_some());
    mount_pending.unwrap().record(IntegrationOutcome::Success);

    let (_, alist_pending) = send_measured_deferred(
        IntegrationTarget::Alist,
        client.get(format!("{}/redirect", base)),
    )
    .await
    .unwrap();
    assert!(alist_pending.is_none());

    let (resp_404, err_pending) = send_measured_deferred(
        IntegrationTarget::Alist,
        client.get(format!("{}/err404", base)),
    )
    .await
    .unwrap();
    assert_eq!(resp_404.status(), StatusCode::NOT_FOUND);
    assert!(err_pending.is_none());
}

#[test]
fn circuit_breaker_target_key_and_state_transitions() {
    assert_eq!(
        circuit_breaker_target_key("  HTTPS://API.Example.COM:8443/v1/path/?token=abc#frag  "),
        "https://api.example.com:8443/v1/path"
    );
    assert_eq!(
        circuit_breaker_target_key("http://example.com/"),
        "http://example.com"
    );
    assert_eq!(circuit_breaker_target_key("  not a url/// "), "not a url");

    let reg = Arc::new(CircuitBreakerRegistry::new());
    let policy = CircuitBreakerPolicy {
        failure_threshold: 0,
        base_cooldown: Duration::from_millis(20),
        max_cooldown: Duration::from_millis(60),
    };

    // failure_threshold == 0 clamps to 1, so a single failure opens the circuit.
    let permit = reg
        .acquire(IntegrationTarget::Rclone, "http://host-a", policy)
        .unwrap();
    assert!(!permit.is_half_open());
    permit.record_failure(Some(Duration::from_secs(30)));
    let remaining = reg
        .is_open(IntegrationTarget::Rclone, "http://host-a")
        .expect("circuit should be open");
    assert!(remaining <= policy.max_cooldown);

    // Clear resets all tracked entries.
    reg.clear();
    assert_eq!(reg.entry_count(), 0);
    assert!(reg
        .is_open(IntegrationTarget::Rclone, "http://host-a")
        .is_none());

    // Zero cooldown lets us exercise HalfOpen probe drop release and record_reachable.
    let instant_policy = CircuitBreakerPolicy {
        failure_threshold: 1,
        base_cooldown: Duration::ZERO,
        max_cooldown: Duration::ZERO,
    };
    let p1 = reg
        .acquire(
            IntegrationTarget::MoviePilot,
            "http://host-b",
            instant_policy,
        )
        .unwrap();
    p1.record_failure(None);

    let probe_dropped = reg
        .acquire(
            IntegrationTarget::MoviePilot,
            "http://host-b",
            instant_policy,
        )
        .unwrap();
    assert!(probe_dropped.is_half_open());
    // While probe is in flight, concurrent acquire is rejected.
    assert!(reg
        .acquire(
            IntegrationTarget::MoviePilot,
            "http://host-b",
            instant_policy
        )
        .is_err());
    drop(probe_dropped);

    // Dropping the unresolved half-open probe releases the slot for a new probe.
    let probe_reachable = reg
        .acquire(
            IntegrationTarget::MoviePilot,
            "http://host-b",
            instant_policy,
        )
        .unwrap();
    assert!(probe_reachable.is_half_open());
    probe_reachable.record_reachable();

    // After record_reachable on half-open, circuit is closed again.
    let closed_again = reg
        .acquire(
            IntegrationTarget::MoviePilot,
            "http://host-b",
            instant_policy,
        )
        .unwrap();
    assert!(!closed_again.is_half_open());
    closed_again.record_success();
}

#[tokio::test]
async fn send_measured_bounded_retry_handles_zero_attempts_retry_after_recovery_and_cancel() {
    let flaky_hits = Arc::new(AtomicUsize::new(0));
    let flaky_srv = Arc::clone(&flaky_hits);
    let ra_hits = Arc::new(AtomicUsize::new(0));
    let ra_srv = Arc::clone(&ra_hits);

    let app = Router::new()
        .route(
            "/flaky",
            get(move || {
                let hits = Arc::clone(&flaky_srv);
                async move {
                    if hits.fetch_add(1, Ordering::SeqCst) < 2 {
                        StatusCode::SERVICE_UNAVAILABLE
                    } else {
                        StatusCode::OK
                    }
                }
            }),
        )
        .route(
            "/retry-after-large",
            get(move || {
                let hits = Arc::clone(&ra_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(axum::http::header::RETRY_AFTER, "60")],
                    )
                }
            }),
        );
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();

    // Pre-cancelled signal returns Cancelled without sending.
    let ctrl = JobControl::new();
    ctrl.cancel();
    let mut cancel = CancelSignal::from_dispatcher(&disp, Some(&ctrl));
    let pre = send_measured_bounded_retry(
        IntegrationTarget::Alist,
        RetryPolicy::outbound_default(),
        &mut cancel,
        || disp.lan_client.get(format!("{}/flaky", base)),
    )
    .await;
    assert!(matches!(pre, Err(RetrySendError::Cancelled)));
    assert_eq!(flaky_hits.load(Ordering::SeqCst), 0);

    // 503 twice then 200 succeeds on attempt 3 with fast local policy.
    let fast_policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
        max_retry_after: Duration::from_secs(2),
    };
    let mut active = CancelSignal::from_dispatcher(&disp, None);
    let (resp, pending) =
        send_measured_bounded_retry(IntegrationTarget::Alist, fast_policy, &mut active, || {
            disp.lan_client.get(format!("{}/flaky", base))
        })
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    if let Some(m) = pending {
        m.record(IntegrationOutcome::Success);
    }
    assert_eq!(flaky_hits.load(Ordering::SeqCst), 3);

    // Retry-After exceeding max_retry_after fails fast on attempt 1.
    let (resp_429, _) =
        send_measured_bounded_retry(IntegrationTarget::Alist, fast_policy, &mut active, || {
            disp.lan_client.get(format!("{}/retry-after-large", base))
        })
        .await
        .unwrap();
    assert_eq!(resp_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ra_hits.load(Ordering::SeqCst), 1);

    // max_attempts == 0 clamps to 1 attempt.
    let zero_policy = RetryPolicy {
        max_attempts: 0,
        ..fast_policy
    };
    let (resp_zero, _) =
        send_measured_bounded_retry(IntegrationTarget::Alist, zero_policy, &mut active, || {
            disp.lan_client.get(format!("{}/retry-after-large", base))
        })
        .await
        .unwrap();
    assert_eq!(resp_zero.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ra_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn send_measured_with_retry_enforces_open_circuit_404_reachable_and_half_open_single_attempt()
{
    let err500_hits = Arc::new(AtomicUsize::new(0));
    let err500_srv = Arc::clone(&err500_hits);
    let app = Router::new()
        .route("/not-found", get(|| async { StatusCode::NOT_FOUND }))
        .route(
            "/fail",
            get(move || {
                let hits = Arc::clone(&err500_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        );
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();
    let mut active = CancelSignal::from_dispatcher(&disp, None);

    // 404 is reachable and does not open the circuit even with threshold 1.
    let policy = ResiliencePolicy {
        retry: RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(20),
            max_retry_after: Duration::from_secs(2),
        },
        breaker: CircuitBreakerPolicy {
            failure_threshold: 1,
            base_cooldown: Duration::from_secs(30),
            max_cooldown: Duration::from_secs(60),
        },
    };
    let url_404 = format!("{}/not-found", base);
    let (resp, _) = send_measured_with_retry(
        &disp,
        IntegrationTarget::Rclone,
        &url_404,
        policy,
        &mut active,
        || disp.lan_client.get(&url_404),
    )
    .await
    .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert!(disp
        .circuit_breakers
        .is_open(
            IntegrationTarget::Rclone,
            &circuit_breaker_target_key(&url_404)
        )
        .is_none());

    // Half-open probe enforces max_attempts == 1 even when retry.max_attempts == 3.
    let zero_cd_policy = ResiliencePolicy {
        retry: policy.retry,
        breaker: CircuitBreakerPolicy {
            failure_threshold: 1,
            base_cooldown: Duration::ZERO,
            max_cooldown: Duration::ZERO,
        },
    };
    let url_fail = format!("{}/fail", base);
    let key = circuit_breaker_target_key(&url_fail);
    let p = disp
        .circuit_breakers
        .acquire(IntegrationTarget::Rclone, &key, zero_cd_policy.breaker)
        .unwrap();
    p.record_failure(None);

    let (resp_ho, _) = send_measured_with_retry(
        &disp,
        IntegrationTarget::Rclone,
        &url_fail,
        zero_cd_policy,
        &mut active,
        || disp.lan_client.get(&url_fail),
    )
    .await
    .unwrap();
    assert_eq!(resp_ho.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        err500_hits.load(Ordering::SeqCst),
        1,
        "half-open probe must be capped to 1 attempt"
    );

    // Open breaker returns CircuitOpen without issuing an HTTP request.
    let open_key = format!("{}/open-only", base);
    let p_open = disp
        .circuit_breakers
        .acquire(
            IntegrationTarget::Rclone,
            &circuit_breaker_target_key(&open_key),
            policy.breaker,
        )
        .unwrap();
    p_open.record_failure(None);
    let open_res = send_measured_with_retry(
        &disp,
        IntegrationTarget::Rclone,
        &open_key,
        policy,
        &mut active,
        || disp.lan_client.get(&open_key),
    )
    .await;
    assert!(matches!(open_res, Err(RetrySendError::CircuitOpen { .. })));
}
