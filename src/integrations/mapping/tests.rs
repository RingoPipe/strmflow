use super::*;
use crate::models::{EmbyServerConfig, PathRule, RegexMappingRule};

#[test]
fn test_prefix_rules_enforce_segment_boundaries_and_root() {
    let rules = vec![
        PathRule {
            from_prefix: "/mnt/media".to_string(),
            to_prefix: "/emby/media".to_string(),
        },
        PathRule {
            from_prefix: "/".to_string(),
            to_prefix: "/fallback".to_string(),
        },
    ];

    assert_eq!(
        apply_prefix_rules("/mnt/media/Movies/A.strm", &rules),
        "/emby/media/Movies/A.strm"
    );
    assert_eq!(
        apply_prefix_rules("/mnt/media2/Movies/A.strm", &rules),
        "/fallback/mnt/media2/Movies/A.strm"
    );
    assert_eq!(apply_prefix_rules("/mnt/media", &rules), "/emby/media");
}

#[test]
fn test_combined_mappings_apply_shared_then_own_regex_then_prefix() {
    let shared = vec![RegexMappingRule {
        regex: r"^/raw/".to_string(),
        replacement: "/staged/".to_string(),
    }];
    let own = vec![RegexMappingRule {
        regex: r"/staged/anime/".to_string(),
        replacement: "/media/anime/".to_string(),
    }];
    let prefix = vec![PathRule {
        from_prefix: "/media/anime".to_string(),
        to_prefix: "/emby/anime".to_string(),
    }];

    let (mapped, changed) = apply_combined_mappings("/raw/anime/ep1.strm", &shared, &own, &prefix);
    assert!(changed);
    assert_eq!(mapped, "/emby/anime/ep1.strm");

    let compiled_shared = compile_regex_rules(&shared);
    let compiled = CompiledPathMappings::compile(&own, &prefix);
    assert_eq!(
        compiled.apply("/raw/anime/ep1.strm", &compiled_shared),
        (mapped, true)
    );
}

fn make_emby_server(
    id: &str,
    name: &str,
    host: &str,
    api_key: &str,
    from_prefix: &str,
    to_prefix: &str,
) -> EmbyServerConfig {
    EmbyServerConfig {
        id: id.to_string(),
        name: name.to_string(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: host.to_string(),
        public_host: String::new(),
        api_key: api_key.to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: from_prefix.to_string(),
            to_prefix: to_prefix.to_string(),
        }],
    }
}

#[test]
fn test_resolve_emby_webhook_server_priority_and_explicit_unknown() {
    let servers = vec![
        make_emby_server(
            "srv-a",
            "Alpha",
            "http://emby-a:8096",
            "key-a",
            "/local/a",
            "/media/a",
        ),
        make_emby_server(
            "srv-b",
            "Beta",
            "http://emby-b:8096",
            "key-b",
            "/local/b",
            "/media/b",
        ),
    ];

    let payload = serde_json::json!({
        "Server": { "Id": "srv-b", "Name": "Beta" },
        "Item": { "Path": "/media/a/movie.strm" }
    });
    let hints = extract_emby_webhook_server_hints(&payload, None);
    match resolve_emby_webhook_server(&servers, hints) {
        EmbyServerResolution::Matched(srv) => assert_eq!(srv.id, "srv-b"),
        other => panic!("expected srv-b match, got {:?}", other),
    }

    let unknown_hints = extract_emby_webhook_server_hints(&payload, Some("srv-missing"));
    assert!(matches!(
        resolve_emby_webhook_server(&servers, unknown_hints),
        EmbyServerResolution::ExplicitServerUnknown
    ));
    assert_eq!(
        resolve_emby_aggregate_server_key(&servers, unknown_hints),
        "unknown:srv-missing"
    );
}

#[test]
fn test_prefix_rule_edge_cases_windows_drive_trailing_slash_and_empty_targets() {
    use super::normalize::{apply_normalized_prefix_rule, join_prefix_and_rel};

    assert_eq!(join_prefix_and_rel("", ""), "/");
    assert_eq!(join_prefix_and_rel("", "///a/b"), "/a/b");
    assert_eq!(join_prefix_and_rel("/dst/", "/a/b"), "/dst/a/b");
    assert_eq!(join_prefix_and_rel("/dst", ""), "/dst");

    assert_eq!(apply_normalized_prefix_rule("/a/b", "", "/dst"), None);
    assert_eq!(
        apply_normalized_prefix_rule("C:/Media/Show/ep1.strm", "C:/", "/mnt/c"),
        Some("/mnt/c/Media/Show/ep1.strm".to_string())
    );
    assert_eq!(
        apply_normalized_prefix_rule("/mnt/media/", "/mnt/media", ""),
        Some("/".to_string())
    );
    assert_eq!(
        apply_normalized_prefix_rule("/mnt/media/", "/mnt/media", "/emby"),
        Some("/emby/".to_string())
    );
    assert_eq!(
        apply_normalized_prefix_rule("/mnt/media/", "/mnt/media", "/emby/"),
        Some("/emby/".to_string())
    );
    assert_eq!(
        apply_normalized_prefix_rule("/mnt/media_extra/a.strm", "/mnt/media", "/emby"),
        None
    );
}

#[test]
fn test_compiled_mappings_skip_invalid_regex_and_normalize_backslashes() {
    let invalid_and_backslash = vec![
        RegexMappingRule {
            regex: "   ".to_string(),
            replacement: "/ignored".to_string(),
        },
        RegexMappingRule {
            regex: "[unclosed".to_string(),
            replacement: "/ignored".to_string(),
        },
        RegexMappingRule {
            regex: r"^/win/".to_string(),
            replacement: r"\mapped\".to_string(),
        },
    ];
    let prefix = vec![PathRule {
        from_prefix: "/mapped".to_string(),
        to_prefix: "/final".to_string(),
    }];

    let compiled = CompiledPathMappings::compile(&invalid_and_backslash, &prefix);
    let (out, matched) = compiled.apply(r"\win\movie.strm", &[]);
    assert!(matched);
    assert_eq!(out, "/final/movie.strm");

    let noop_prefix = CompiledPathMappings::compile(
        &[],
        &[PathRule {
            from_prefix: "/same".to_string(),
            to_prefix: "/same".to_string(),
        }],
    );
    let (unchanged, was_matched) = noop_prefix.apply("/same/item.strm", &[]);
    assert_eq!(unchanged, "/same/item.strm");
    assert!(!was_matched);
}

#[test]
fn test_reverse_apply_prefix_rules_prefers_longest_matching_to_prefix() {
    let rules = vec![
        PathRule {
            from_prefix: "".to_string(),
            to_prefix: "/emby/media/movies".to_string(),
        },
        PathRule {
            from_prefix: "/local/root".to_string(),
            to_prefix: "/emby/media".to_string(),
        },
        PathRule {
            from_prefix: "/local/movies".to_string(),
            to_prefix: "/emby/media/movies".to_string(),
        },
    ];

    let (score, mapped) =
        reverse_apply_prefix_rules_with_score(r"\emby\media\movies\A.strm", &rules).unwrap();
    assert_eq!(score, "/emby/media/movies".len());
    assert_eq!(mapped, "/local/movies/A.strm");
    assert_eq!(
        reverse_apply_prefix_rules_with_score("/other/A.strm", &rules),
        None
    );
}

#[test]
fn test_emby_server_resolution_fallbacks_and_reverse_map_isolation() {
    let mut disabled = make_emby_server(
        "srv-off",
        "Disabled",
        "http://emby-off:8096",
        "k0",
        "/local/off",
        "/media/off",
    );
    disabled.enabled = false;
    let no_id = make_emby_server(
        "",
        "FallbackHost",
        "http://Emby-Host:8096",
        "k1",
        "/local/a",
        "/media/a",
    );
    let named = make_emby_server(
        "srv-2",
        "MainServer",
        "http://emby-2:8096",
        "",
        "/local/b",
        "/media/b",
    );
    let servers = vec![disabled, no_id, named];

    // Flat ServerName fallback matches case-insensitively.
    let flat_payload = serde_json::json!({
        "ServerName": "mainserver",
        "Item": { "Path": "/media/b/ep1.strm" }
    });
    let hints = extract_emby_webhook_server_hints(&flat_payload, None);
    match resolve_emby_webhook_server(&servers, hints) {
        EmbyServerResolution::Matched(srv) => assert_eq!(srv.id, "srv-2"),
        other => panic!("expected srv-2, got {other:?}"),
    }
    assert_eq!(
        resolve_emby_aggregate_server_key(&servers, hints),
        "srv:srv-2"
    );

    // No hints falls back to first enabled server with credentials and uses host: key when id is empty.
    let empty_payload = serde_json::json!({});
    let empty_hints = extract_emby_webhook_server_hints(&empty_payload, None);
    assert_eq!(
        resolve_emby_aggregate_server_key(&servers, empty_hints),
        "host:http://emby-host:8096"
    );

    // Explicit unknown server_id prevents cross-server reverse mapping.
    assert_eq!(
        reverse_map_emby_path(r"\media\b\ep1.strm", &servers, Some("unknown"), None, None),
        "/media/b/ep1.strm"
    );
    // Explicit matched server without matching prefix does not fall back to other servers.
    assert_eq!(
        reverse_map_emby_path(r"\media\a\ep1.strm", &servers, Some("srv-2"), None, None),
        "/media/a/ep1.strm"
    );
    // Matching explicit server reverse-maps using its own rules.
    assert_eq!(
        reverse_map_emby_path(r"\media\b\ep1.strm", &servers, Some("SRV-2"), None, None),
        "/local/b/ep1.strm"
    );
}

#[test]
fn test_emby_enrichment_fallback_empty_servers_and_payload_name_reverse_fallback() {
    let mut disabled =
        make_emby_server("srv-dis", "Disabled", "http://d:8096", "k", "/l/d", "/m/d");
    disabled.enabled = false;
    let no_creds = make_emby_server("", "NoCreds", "http://nocreds:8096", "  ", "/l/n", "/m/n");
    let valid_b = make_emby_server("srv-b", "Beta", "http://b:8096", "key-b", "/l/b", "/m/b");
    let servers = vec![disabled, no_creds, valid_b];

    // Enrichment fallback skips disabled and credential-less servers.
    match resolve_emby_enrichment_server(&servers, EmbyWebhookServerHints::default()) {
        EmbyServerResolution::Matched(srv) => assert_eq!(srv.id, "srv-b"),
        other => panic!("expected srv-b fallback, got {:?}", other),
    }

    // Empty server list yields empty aggregate key and normalized slashes for reverse mapping.
    assert_eq!(
        resolve_emby_aggregate_server_key(&[], EmbyWebhookServerHints::default()),
        ""
    );
    assert_eq!(
        reverse_map_emby_path(r"\raw\ep1.strm", &[], None, None, None),
        "/raw/ep1.strm"
    );

    // Matched by payload name (no explicit server_id) with unmatched rule falls back to longest enabled prefix.
    assert_eq!(
        reverse_map_emby_path("/m/b/ep1.strm", &servers, None, None, Some("NoCreds")),
        "/l/b/ep1.strm"
    );
}

#[tokio::test]
async fn test_mount_probe_remote_outcomes_empty_rule_and_panic_guard() {
    use crate::integrations::IntegrationDispatcher;
    use crate::models::CloudStatusRule;
    use axum::{http::StatusCode, routing::get, Router};
    use std::time::Duration;

    let app = Router::new()
        .route("/ok", get(|| async { StatusCode::OK }))
        .route(
            "/redir",
            get(|| async { (StatusCode::FOUND, [(axum::http::header::LOCATION, "/ok")]) }),
        )
        .route("/down", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let disp = IntegrationDispatcher::new().unwrap();

    // Empty rule fails cleanly.
    let empty_rule = CloudStatusRule {
        id: "empty".into(),
        name: "EmptyRule".into(),
        enabled: true,
        sign_file: "   ".into(),
        sign_file_url: "   ".into(),
    };
    let empty_err = check_mount_rule_with_timeout(&disp, &empty_rule, Duration::from_secs(2))
        .await
        .unwrap_err();
    assert!(empty_err.to_string().contains("未填写标志文件路径或 URL"));

    // Remote 200 and 302 succeed; 503 fails.
    for (path, expect_ok) in [("/ok", true), ("/redir", true), ("/down", false)] {
        let rule = CloudStatusRule {
            id: path.into(),
            name: "Remote".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: format!("{}{}", base, path),
        };
        let res = check_mount_rule_with_timeout(&disp, &rule, Duration::from_secs(2)).await;
        assert_eq!(
            res.is_ok(),
            expect_ok,
            "unexpected result for {}: {:?}",
            path,
            res
        );
    }

    // AccessDenied, Error, and panicking blocking probe clean up in-flight dedup map.
    let denied = probe_local_outcome_with_timeout(
        &disp,
        "key-denied",
        "/mnt/denied",
        Duration::from_secs(2),
        || LocalProbeOutcome::AccessDenied("forbidden path".to_string()),
    )
    .await
    .unwrap_err();
    assert!(denied.to_string().contains("forbidden path"));

    let io_err = probe_local_outcome_with_timeout(
        &disp,
        "key-err",
        "/mnt/err",
        Duration::from_secs(2),
        || LocalProbeOutcome::Error("io fault".to_string()),
    )
    .await
    .unwrap_err();
    assert!(io_err.to_string().contains("io fault"));

    let panic_err = probe_local_outcome_with_timeout(
        &disp,
        "key-panic",
        "/mnt/panic",
        Duration::from_secs(2),
        || panic!("simulated blocking probe panic"),
    )
    .await
    .unwrap_err();
    assert!(panic_err
        .to_string()
        .contains("blocking probe task panicked"));
    assert!(!disp.in_flight_local_probes.lock().contains_key("key-panic"));

    server.abort();
}

#[test]
fn test_mapping_handles_empty_whitespace_and_unicode_paths() {
    let rules = vec![PathRule {
        from_prefix: "/云盘/剧集".to_string(),
        to_prefix: "/mnt/媒体库/剧集".to_string(),
    }];
    let compiled = CompiledPathMappings::compile(&[], &rules);

    let (empty_out, empty_matched) = compiled.apply("", &[]);
    assert_eq!(empty_out, "");
    assert!(!empty_matched);

    let (ws_out, ws_matched) = compiled.apply("   ", &[]);
    assert_eq!(ws_out, "   ");
    assert!(!ws_matched);

    let (cjk_out, cjk_matched) = compiled.apply(r"\云盘\剧集\葬送的芙莉莲\第01集 🎬.strm", &[]);
    assert!(cjk_matched);
    assert_eq!(cjk_out, "/mnt/媒体库/剧集/葬送的芙莉莲/第01集 🎬.strm");

    let (rev_score, rev_mapped) = reverse_apply_prefix_rules_with_score(
        r"\mnt\媒体库\剧集\葬送的芙莉莲\第01集 🎬.strm",
        &rules,
    )
    .expect("reverse Unicode path mapping should match");
    assert_eq!(rev_score, "/mnt/媒体库/剧集".len());
    assert_eq!(rev_mapped, "/云盘/剧集/葬送的芙莉莲/第01集 🎬.strm");
    assert_eq!(reverse_apply_prefix_rules_with_score("", &rules), None);
}

#[tokio::test]
async fn test_mount_probe_cancels_local_probe_and_stalled_remote_drain() {
    use crate::integrations::IntegrationDispatcher;
    use crate::models::CloudStatusRule;
    use axum::{body::Body, http::StatusCode, routing::get, Router};
    use futures::stream;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::{watch, Notify};

    // Local probe cancels promptly when dispatcher shutdown fires.
    let (local_tx, local_rx) = watch::channel(false);
    let local_disp = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(local_rx);
    let (probe_started_tx, probe_started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let local_canceller = tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || probe_started_rx.recv()).await;
        local_tx.send_replace(true);
    });
    let local_err = tokio::time::timeout(
        Duration::from_millis(600),
        probe_local_outcome_with_timeout(
            &local_disp,
            "cancel-local-key",
            "/mnt/cancel-sign",
            Duration::from_secs(10),
            move || {
                let _ = probe_started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(2));
                LocalProbeOutcome::Present
            },
        ),
    )
    .await
    .expect("local mount probe should cancel promptly")
    .unwrap_err();
    let _ = release_tx.send(());
    local_canceller.await.unwrap();
    assert!(
        local_err.to_string().contains("已取消"),
        "expected cancellation error, got: {}",
        local_err
    );

    // Remote probe cancels as error (not false success) when shutdown fires during body drain.
    let drain_started = Arc::new(Notify::new());
    let drain_started_srv = Arc::clone(&drain_started);
    let app = Router::new().route(
        "/stall-drain",
        get(move || {
            let notify = Arc::clone(&drain_started_srv);
            async move {
                let body = Body::from_stream(stream::unfold(Some(notify), |state| async move {
                    if let Some(n) = state {
                        n.notify_one();
                        return Some((Ok::<Vec<u8>, std::io::Error>(b"ok".to_vec()), None));
                    }
                    std::future::pending::<Option<(Result<Vec<u8>, std::io::Error>, _)>>().await
                }));
                axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .body(body)
                    .unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (remote_tx, remote_rx) = watch::channel(false);
    let remote_disp = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(remote_rx);
    let drain_wait = Arc::clone(&drain_started);
    let remote_canceller = tokio::spawn(async move {
        drain_wait.notified().await;
        remote_tx.send_replace(true);
    });

    let rule = CloudStatusRule {
        id: "stall".into(),
        name: "StallDrain".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: format!("http://{}/stall-drain", addr),
    };
    let remote_err = tokio::time::timeout(
        Duration::from_millis(600),
        check_mount_rule_with_timeout(&remote_disp, &rule, Duration::from_secs(2)),
    )
    .await
    .expect("remote mount probe should cancel promptly during body drain")
    .unwrap_err();
    assert!(
        remote_err.to_string().contains("已取消"),
        "expected cancellation error during drain, got: {}",
        remote_err
    );

    remote_canceller.await.unwrap();
    server.abort();
}
