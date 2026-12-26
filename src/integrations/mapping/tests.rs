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
fn test_normalize_and_reverse_prefix_rules_edge_cases() {
    let rules = vec![
        PathRule {
            from_prefix: "   ".to_string(),
            to_prefix: "/ignored".to_string(),
        },
        PathRule {
            from_prefix: "/mnt/a".to_string(),
            to_prefix: "".to_string(),
        },
        PathRule {
            from_prefix: "/mnt/b".to_string(),
            to_prefix: "/".to_string(),
        },
        PathRule {
            from_prefix: "/mnt/c".to_string(),
            to_prefix: "/dest/c".to_string(),
        },
    ];
    assert_eq!(compile_prefix_rules(&rules).len(), 3);
    assert_eq!(apply_prefix_rules("/mnt/a/", &rules), "/");
    assert_eq!(apply_prefix_rules("/mnt/a/file.strm", &rules), "/file.strm");
    assert_eq!(apply_prefix_rules("/mnt/b/", &rules), "/");
    assert_eq!(apply_prefix_rules("/mnt/c/", &rules), "/dest/c/");

    // Reverse mapping skips blank prefixes and selects longest matching to_prefix.
    let rev_rules = vec![
        PathRule {
            from_prefix: "".to_string(),
            to_prefix: "/media/movies".to_string(),
        },
        PathRule {
            from_prefix: "/local/root".to_string(),
            to_prefix: "/media".to_string(),
        },
        PathRule {
            from_prefix: "/local/movies".to_string(),
            to_prefix: "/media/movies".to_string(),
        },
    ];
    let (score, mapped) =
        reverse_apply_prefix_rules_with_score(r"\media\movies\A.strm", &rev_rules).unwrap();
    assert_eq!(score, "/media/movies".len());
    assert_eq!(mapped, "/local/movies/A.strm");
    assert!(reverse_apply_prefix_rules_with_score("/other/A.strm", &rev_rules).is_none());
}

#[test]
fn test_emby_server_resolution_fallbacks_and_reverse_mapping_boundaries() {
    // Top-level ServerId/ServerName fallback when nested Server object is absent.
    let flat_payload = serde_json::json!({
        "ServerId": "SRV-A",
        "ServerName": "Alpha",
        "Item": { "Path": "/media/a/movie.strm" }
    });
    let flat_hints = extract_emby_webhook_server_hints(&flat_payload, None);
    assert_eq!(flat_hints.payload_server_id, Some("SRV-A"));
    assert_eq!(flat_hints.payload_server_name, Some("Alpha"));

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

    // Empty server id uses host:... for aggregate key; no servers yields empty key.
    let nocreds_hints = EmbyWebhookServerHints {
        payload_server_name: Some("  nocreds  "),
        ..Default::default()
    };
    assert_eq!(
        resolve_emby_aggregate_server_key(&servers, nocreds_hints),
        "host:http://nocreds:8096"
    );
    assert_eq!(
        resolve_emby_aggregate_server_key(&[], EmbyWebhookServerHints::default()),
        ""
    );

    // Explicit query server_id without matching path rule must not cross-map to another server.
    assert_eq!(
        reverse_map_emby_path(r"\m\b\ep1.strm", &servers, Some("srv-missing"), None, None),
        "/m/b/ep1.strm"
    );
    // Matched by payload name (no explicit server_id) with unmatched rule falls back to longest enabled prefix.
    assert_eq!(
        reverse_map_emby_path("/m/b/ep1.strm", &servers, None, None, Some("NoCreds")),
        "/l/b/ep1.strm"
    );
    // No enabled servers returns normalized slashes.
    assert_eq!(
        reverse_map_emby_path(r"\raw\ep1.strm", &[], None, None, None),
        "/raw/ep1.strm"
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
