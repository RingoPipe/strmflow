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
