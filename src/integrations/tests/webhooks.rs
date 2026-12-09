use super::super::*;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;

#[tokio::test]
async fn test_notify_outbound_webhooks_dispatches_concurrently_and_preserves_hmac() {
    use axum::{body::Bytes, http::HeaderMap, routing::post, Router};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let secret = "super-secret-hmac-key";
    let hits = Arc::new(AtomicUsize::new(0));
    let valid_sigs = Arc::new(AtomicUsize::new(0));
    let mut hooks = Vec::new();
    let mut handles = Vec::new();

    // Spawn 3 mock webhook endpoints, each sleeping 300ms per POST.
    // With 3 hooks x 2 CustomTemplate events = 6 POSTs:
    // Sequential would take >= 1800ms; concurrent hooks + concurrent batches should finish in < 900ms.
    for i in 0..3 {
        let hits_c = hits.clone();
        let sigs_c = valid_sigs.clone();
        let app = Router::new().route(
            "/hook",
            post(move |headers: HeaderMap, body: Bytes| {
                let h = hits_c.clone();
                let s = sigs_c.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    h.fetch_add(1, Ordering::SeqCst);
                    if let Some(sig_hdr) = headers
                        .get("X-StrmFlow-Signature")
                        .and_then(|v| v.to_str().ok())
                    {
                        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
                        mac.update(&body);
                        let expected = format!(
                            "sha256={}",
                            mac.finalize()
                                .into_bytes()
                                .iter()
                                .map(|b| format!("{:02x}", b))
                                .collect::<String>()
                        );
                        if sig_hdr == expected {
                            s.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    axum::http::StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        hooks.push(OutboundWebhookConfig {
            id: format!("wh_{}", i),
            name: format!("Hook-{}", i),
            enabled: true,
            url: format!("http://{}/hook", addr),
            format: WebhookFormat::CustomTemplate,
            custom_body_template: String::new(),
            secret: secret.into(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: true,
            expand_folder_delete: false,
            regex_mappings: vec![],
            path_mappings: vec![],
        });
    }

    let events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/A/A.mkv".into(),
            local_path: "/strm/Movies/A/A.strm".into(),
            file_size: 100,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/B/B.mkv".into(),
            local_path: "/strm/Movies/B/B.strm".into(),
            file_size: 200,
        },
    ];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let t0 = std::time::Instant::now();
    let logs = dispatcher
        .notify_outbound_webhooks(&hooks, "TaskA", "drv1", &events, &["/strm/Movies".into()])
        .await;
    let elapsed = t0.elapsed();

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), 6);
    assert_eq!(valid_sigs.load(Ordering::SeqCst), 6);
    assert_eq!(logs.len(), 6);
    assert!(
        elapsed < Duration::from_millis(1200),
        "3 hooks x 2 batches (300ms each) should dispatch concurrently (<1.2s), took {:?}",
        elapsed
    );
}

#[tokio::test]
async fn test_notify_outbound_webhooks_bounded_concurrent_deterministic_order_and_isolation() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut hooks = Vec::new();
    let mut handles = Vec::new();
    let mut max_in_flight_per_hook = Vec::new();

    for i in 0..2 {
        let cur = Arc::new(AtomicUsize::new(0));
        let mx = Arc::new(AtomicUsize::new(0));
        max_in_flight_per_hook.push(mx.clone());

        let app = Router::new().route(
            "/hook",
            post(move || {
                let c = cur.clone();
                let m = mx.clone();
                async move {
                    let now = c.fetch_add(1, Ordering::SeqCst) + 1;
                    m.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    c.fetch_sub(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        hooks.push(OutboundWebhookConfig {
            id: format!("wh-{}", i),
            name: format!("Hook-{}", i),
            enabled: true,
            url: format!("http://{}/hook", addr),
            format: WebhookFormat::CustomTemplate,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: true,
            expand_folder_delete: false,
            regex_mappings: vec![],
            path_mappings: vec![],
        });
    }

    // 8 distinct directories so optimize_downstream_events keeps all 8 events
    let events: Vec<DownstreamChangeEvent> = (1..=8)
        .map(|i| DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/Drive/Movies/Show{}/ep.mkv", i),
            local_path: format!("/strm/Movies/Show{}/ep.strm", i),
            file_size: 1024,
        })
        .collect();

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let t0 = Instant::now();
    let logs = dispatcher
        .notify_outbound_webhooks(
            &hooks,
            "TaskBatch",
            "drv1",
            &events,
            &["/strm/Movies".into()],
        )
        .await;
    let elapsed = t0.elapsed();

    assert!(
        elapsed < Duration::from_millis(350),
        "2 hooks x 8 payloads (100ms each, cap 4/hook) must complete in <350ms, took {:?}",
        elapsed
    );
    for (idx, mx) in max_in_flight_per_hook.iter().enumerate() {
        let peak = mx.load(Ordering::SeqCst);
        assert!(
            peak <= IntegrationDispatcher::MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET,
            "hook {} exceeded per-hook concurrency cap: {}",
            idx,
            peak
        );
        assert!(
            peak >= 2,
            "hook {} should overlap requests, peak={}",
            idx,
            peak
        );
    }

    // Deterministic hook order and batch label order
    assert_eq!(logs.len(), 16);
    for b in 0..8 {
        assert_eq!(
            logs[b],
            format!("下游管道 [Hook-0] 投递成功 (批次 {}/8)", b + 1)
        );
        assert_eq!(
            logs[8 + b],
            format!("下游管道 [Hook-1] 投递成功 (批次 {}/8)", b + 1)
        );
    }

    // Partial failure isolation: add a failing hook alongside a healthy hook
    let fail_app = Router::new().route(
        "/hook",
        post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fail_addr = fail_listener.local_addr().unwrap();
    handles.push(tokio::spawn(async move {
        let _ = axum::serve(fail_listener, fail_app).await;
    }));
    let mixed_hooks = vec![
        OutboundWebhookConfig {
            id: "wh-fail".into(),
            name: "FailHook".into(),
            enabled: true,
            url: format!("http://{}/hook", fail_addr),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: true,
            expand_folder_delete: false,
            regex_mappings: vec![],
            path_mappings: vec![],
        },
        hooks[0].clone(),
    ];
    let mixed_logs = dispatcher
        .notify_outbound_webhooks(
            &mixed_hooks,
            "TaskIso",
            "drv1",
            &events[..1],
            &["/strm/Movies".into()],
        )
        .await;

    for h in handles {
        h.abort();
    }

    assert_eq!(mixed_logs.len(), 2);
    assert!(mixed_logs[0].contains("FailHook") && mixed_logs[0].contains("HTTP 500"));
    assert!(mixed_logs[1].contains("Hook-0") && mixed_logs[1].contains("投递成功"));
}
