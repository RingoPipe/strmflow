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
