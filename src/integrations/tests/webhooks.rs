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
    let barrier = Arc::new(tokio::sync::Barrier::new(6));
    let mut hooks = Vec::new();
    let mut handles = Vec::new();

    // All 3 hooks x 2 CustomTemplate events = 6 POSTs must overlap at the barrier.
    for i in 0..3 {
        let hits_c = hits.clone();
        let sigs_c = valid_sigs.clone();
        let barrier_c = barrier.clone();
        let app = Router::new().route(
            "/hook",
            post(move |headers: HeaderMap, body: Bytes| {
                let h = hits_c.clone();
                let s = sigs_c.clone();
                let b = barrier_c.clone();
                async move {
                    b.wait().await;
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
    let logs = tokio::time::timeout(
        Duration::from_secs(5),
        dispatcher.notify_outbound_webhooks(
            &hooks,
            "TaskA",
            "drv1",
            &events,
            &["/strm/Movies".into()],
        ),
    )
    .await
    .expect("3 hooks x 2 batches must dispatch concurrently without hitting deadlock guard");

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), 6);
    assert_eq!(valid_sigs.load(Ordering::SeqCst), 6);
    assert_eq!(logs.len(), 6);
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
    let logs = tokio::time::timeout(
        Duration::from_secs(10),
        dispatcher.notify_outbound_webhooks(
            &hooks,
            "TaskBatch",
            "drv1",
            &events,
            &["/strm/Movies".into()],
        ),
    )
    .await
    .expect("bounded webhook dispatch timed out");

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

#[test]
fn test_filter_webhook_events_compiled_mappings_edge_cases_and_raw_rule_gating() {
    use super::super::webhooks::filter_webhook_events;

    let make_hook = |regex_mappings, path_mappings, notify_unmatched| OutboundWebhookConfig {
        id: "wh-filter".into(),
        name: "FilterHook".into(),
        enabled: true,
        url: "http://127.0.0.1:9999/hook".into(),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched,
        expand_folder_delete: false,
        regex_mappings,
        path_mappings,
    };

    let events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: r"\Drive\Anime\Show\E01.mkv".into(),
            local_path: "/strm/Anime/Show/E01.strm".into(),
            file_size: 100,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Keep/Movie/A.mkv".into(),
            local_path: "/strm/Movie/A.strm".into(),
            file_size: 200,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Other/Ignore/B.mkv".into(),
            local_path: "/strm/Ignore/B.strm".into(),
            file_size: 300,
        },
    ];

    // Rule order, invalid/blank skipping, identity regex match, and regex-emitted backslash normalization.
    let hook = make_hook(
        vec![
            RegexMappingRule {
                regex: "[invalid".into(),
                replacement: "/bad".into(),
            },
            RegexMappingRule {
                regex: "   ".into(),
                replacement: "/blank".into(),
            },
            RegexMappingRule {
                regex: "^/Drive/(.*)$".into(),
                replacement: r"\stage\$1".into(),
            },
            RegexMappingRule {
                regex: "^/Keep/(.*)$".into(),
                replacement: "/Keep/$1".into(),
            },
        ],
        vec![PathRule {
            from_prefix: "/stage".into(),
            to_prefix: "/mapped/".into(),
        }],
        false,
    );

    let filtered = filter_webhook_events(&hook, &events);
    assert_eq!(filtered.len(), 2);
    assert_eq!(filtered[0].cloud_rel_path, "/mapped/Anime/Show/E01.mkv");
    assert_eq!(filtered[1].cloud_rel_path, "/Keep/Movie/A.mkv");

    // Raw-rule gating: only invalid/blank regex rules with notify_unmatched=false skips all events.
    let invalid_only_skip = make_hook(
        vec![
            RegexMappingRule {
                regex: "[invalid".into(),
                replacement: "/x".into(),
            },
            RegexMappingRule {
                regex: "  ".into(),
                replacement: "/y".into(),
            },
        ],
        vec![],
        false,
    );
    assert!(filter_webhook_events(&invalid_only_skip, &events).is_empty());

    // With notify_unmatched=true, unmatched events are preserved with normalized slashes.
    let invalid_only_keep = make_hook(
        vec![RegexMappingRule {
            regex: "[invalid".into(),
            replacement: "/x".into(),
        }],
        vec![],
        true,
    );
    let kept = filter_webhook_events(&invalid_only_keep, &events);
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[0].cloud_rel_path, "/Drive/Anime/Show/E01.mkv");

    // Blank prefix rule still counts as raw rule present and skips unmatched when notify_unmatched=false.
    let blank_prefix_skip = make_hook(
        vec![],
        vec![PathRule {
            from_prefix: "   ".into(),
            to_prefix: "/dst".into(),
        }],
        false,
    );
    assert!(filter_webhook_events(&blank_prefix_skip, &events).is_empty());
}

#[test]
fn test_filter_webhook_events_batch_latency_and_equivalence() {
    use super::super::webhooks::filter_webhook_events;

    let hooks: Vec<OutboundWebhookConfig> = (0..4)
        .map(|i| OutboundWebhookConfig {
            id: format!("wh-bench-{}", i),
            name: format!("WH-Bench-{}", i),
            enabled: true,
            url: "http://127.0.0.1:9999/hook".into(),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: false,
            expand_folder_delete: false,
            regex_mappings: vec![
                RegexMappingRule {
                    regex: "[broken".into(),
                    replacement: "/skip".into(),
                },
                RegexMappingRule {
                    regex: format!("^/drive/Hook{}/([0-9]{{4}})/(.*)$", i),
                    replacement: format!("/mapped-{}/$1/$2", i),
                },
                RegexMappingRule {
                    regex: "^/shared/(Anime|Movies)/(.*)$".into(),
                    replacement: "/common/$1/$2".into(),
                },
            ],
            path_mappings: vec![PathRule {
                from_prefix: "/common".into(),
                to_prefix: "/out/".into(),
            }],
        })
        .collect();

    let events: Vec<DownstreamChangeEvent> = (0..2000)
        .map(|i| DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: match i % 3 {
                0 => format!("/drive/Hook{}/2026/Show{}/E{:02}.mkv", i % 4, i % 20, i),
                1 => format!("/shared/Anime/Series{}/E{:02}.mkv", i % 20, i),
                _ => format!("/other/Skip{}/E{:02}.mkv", i % 10, i),
            },
            local_path: format!("/strm/Item{}.strm", i),
            file_size: 1024,
        })
        .collect();
    let baseline_sample_len = 200usize;

    // Uncompiled per-event baseline on a representative prefix to keep debug test time bounded.
    let t_base = Instant::now();
    let mut baseline_outputs = Vec::with_capacity(hooks.len());
    for hook in &hooks {
        let has_rules = !hook.regex_mappings.is_empty() || !hook.path_mappings.is_empty();
        let mut filtered = Vec::new();
        for ev in &events[..baseline_sample_len] {
            let (mapped_cp, matched) = IntegrationDispatcher::apply_combined_mappings(
                &ev.cloud_rel_path,
                &[],
                &hook.regex_mappings,
                &hook.path_mappings,
            );
            if has_rules && !matched && !hook.notify_unmatched {
                continue;
            }
            let mut cloned = ev.clone();
            cloned.cloud_rel_path = mapped_cp;
            filtered.push(cloned);
        }
        baseline_outputs.push(filtered);
    }
    let baseline_elapsed = t_base.elapsed();

    // Precompiled filter_webhook_events batch path across all 2,000 events.
    let t_comp = Instant::now();
    let compiled_outputs: Vec<_> = hooks
        .iter()
        .map(|hook| filter_webhook_events(hook, &events))
        .collect();
    let compiled_elapsed = t_comp.elapsed();

    // Verify exact equivalence on the baseline sample.
    for (idx, (hook, baseline)) in hooks.iter().zip(baseline_outputs.iter()).enumerate() {
        let compiled_sample = filter_webhook_events(hook, &events[..baseline_sample_len]);
        assert_eq!(
            compiled_sample.len(),
            baseline.len(),
            "hook {} count mismatch",
            idx
        );
        for (c, b) in compiled_sample.iter().zip(baseline.iter()) {
            assert_eq!(c.cloud_rel_path, b.cloud_rel_path);
        }
        assert!(compiled_outputs[idx].len() > baseline.len());
    }

    let baseline_per_ev_us = baseline_elapsed.as_secs_f64() * 1e6 / baseline_sample_len as f64;
    let compiled_per_ev_us = compiled_elapsed.as_secs_f64() * 1e6 / events.len() as f64;
    eprintln!(
        "[bench] webhooks 4 hooks: baseline({} events)={:?} ({:.1}us/ev), compiled({} events)={:?} ({:.1}us/ev), speedup={:.2}x",
        baseline_sample_len,
        baseline_elapsed,
        baseline_per_ev_us,
        events.len(),
        compiled_elapsed,
        compiled_per_ev_us,
        baseline_per_ev_us / compiled_per_ev_us.max(1e-9)
    );
    assert!(
        compiled_elapsed < baseline_elapsed,
        "expected precompiled webhook filtering for {} events ({:?}) to beat per-event recompilation for {} events ({:?})",
        events.len(),
        compiled_elapsed,
        baseline_sample_len,
        baseline_elapsed
    );
}

#[tokio::test]
async fn test_outbound_webhooks_retry_429_5xx_drain_hmac_and_dispatch_report() {
    use axum::{
        body::Bytes,
        http::{header, HeaderMap, StatusCode},
        routing::post,
        Router,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let secret = "retry-hmac-secret";
    let flaky_hits = Arc::new(AtomicUsize::new(0));
    let flaky_valid_sigs = Arc::new(AtomicUsize::new(0));
    let bad_req_hits = Arc::new(AtomicUsize::new(0));
    let down_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/flaky",
            post({
                let hits = flaky_hits.clone();
                let sigs = flaky_valid_sigs.clone();
                move |headers: HeaderMap, body: Bytes| async move {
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
                            sigs.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    let attempt = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    match attempt {
                        1 => (
                            StatusCode::TOO_MANY_REQUESTS,
                            [(header::RETRY_AFTER, "0")],
                            "rate limited body to drain",
                        ),
                        2 => (
                            StatusCode::SERVICE_UNAVAILABLE,
                            [(header::RETRY_AFTER, "0")],
                            "temporary outage body to drain",
                        ),
                        _ => (
                            StatusCode::OK,
                            [(header::RETRY_AFTER, "0")],
                            "ok body to drain",
                        ),
                    }
                }
            }),
        )
        .route(
            "/bad-request",
            post({
                let hits = bad_req_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::BAD_REQUEST, "invalid payload body to drain")
                }
            }),
        )
        .route(
            "/always-down",
            post({
                let hits = down_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        [(header::RETRY_AFTER, "0")],
                        "still down",
                    )
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let make_hook = |id: &str, name: &str, path: &str, sec: &str| OutboundWebhookConfig {
        id: id.into(),
        name: name.into(),
        enabled: true,
        url: format!("http://{}{}", addr, path),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: sec.into(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    };

    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/Demo/a.mkv".into(),
        local_path: "/strm/Movies/Demo/a.strm".into(),
        file_size: 128,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let hooks = vec![
        make_hook("wh-flaky", "FlakyHook", "/flaky", secret),
        make_hook("wh-400", "BadReqHook", "/bad-request", ""),
        make_hook("wh-down", "DownHook", "/always-down", ""),
    ];

    let report = dispatcher
        .notify_outbound_webhooks_preoptimized_report(&hooks, "RetryTask", "drv-1", &events)
        .await;

    handle.abort();

    assert_eq!(flaky_hits.load(Ordering::SeqCst), 3);
    assert_eq!(
        flaky_valid_sigs.load(Ordering::SeqCst),
        3,
        "HMAC signature must be preserved on every retry attempt"
    );
    assert_eq!(
        bad_req_hits.load(Ordering::SeqCst),
        1,
        "HTTP 400 must not be retried"
    );
    assert_eq!(
        down_hits.load(Ordering::SeqCst),
        3,
        "persistent HTTP 503 must stop after bounded 3 attempts"
    );

    assert_eq!(report.succeeded, 1);
    assert_eq!(report.failed.len(), 2);
    assert!(report.has_failures());

    let classified = report.into_classified_logs();
    assert_eq!(classified.len(), 3);
    assert!(
        !classified[0].0
            && classified[0].1.contains("FlakyHook")
            && classified[0].1.contains("投递成功")
    );
    assert!(
        classified[1].0
            && classified[1].1.contains("BadReqHook")
            && classified[1].1.contains("HTTP 400")
    );
    assert!(
        classified[2].0
            && classified[2].1.contains("DownHook")
            && classified[2].1.contains("HTTP 503")
    );
}

#[tokio::test]
async fn test_outbound_webhook_test_probe_is_single_shot_on_http_500() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/probe",
        post({
            let hits = Arc::clone(&hits);
            move || async move {
                hits.fetch_add(1, Ordering::SeqCst);
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let hook = OutboundWebhookConfig {
        id: "wh-probe".into(),
        name: "ProbeHook".into(),
        enabled: true,
        url: format!("http://{}/probe", addr),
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
    };
    let ev = DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/Probe/a.mkv".into(),
        local_path: "/strm/Movies/Probe/a.strm".into(),
        file_size: 1024,
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = dispatcher
        .test_outbound_webhooks(&[hook], "Manual-Test", "test_drive", &[ev], &[])
        .await;

    handle.abort();

    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "POST /api/test/outbound-webhook must be single-shot with no retries on HTTP 500"
    );
    assert_eq!(logs.len(), 1);
    assert!(logs[0].contains("HTTP 500"), "unexpected log: {}", logs[0]);
}

#[tokio::test]
async fn test_outbound_webhooks_empty_disabled_and_blank_url_boundaries() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/hook",
        post({
            let h = Arc::clone(&hits);
            move || {
                let h = Arc::clone(&h);
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let ev = DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/Demo/a.mkv".into(),
        local_path: "/strm/Movies/Demo/a.strm".into(),
        file_size: 1024,
    };
    let active_hook = OutboundWebhookConfig {
        id: "wh-active".into(),
        name: "ActiveHook".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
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
    };
    let disabled_hook = OutboundWebhookConfig {
        id: "wh-disabled".into(),
        name: "DisabledHook".into(),
        enabled: false,
        ..active_hook.clone()
    };
    let blank_url_hook = OutboundWebhookConfig {
        id: "wh-blank".into(),
        name: "BlankUrlHook".into(),
        url: "   ".into(),
        ..active_hook.clone()
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Empty events slice produces no network calls and no logs
    let empty_ev_logs = dispatcher
        .notify_outbound_webhooks(std::slice::from_ref(&active_hook), "Task", "drv", &[], &[])
        .await;
    assert!(empty_ev_logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Disabled and blank-URL hooks are skipped without sending requests
    let skipped_logs = dispatcher
        .notify_outbound_webhooks(&[disabled_hook, blank_url_hook], "Task", "drv", &[ev], &[])
        .await;
    assert!(skipped_logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}
