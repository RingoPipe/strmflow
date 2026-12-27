use super::aggregate::build_snapshot_cache_key;
use super::mapping::build_poster_item;
use crate::models::EmbyServerConfig;
use serde_json::json;

fn sample_server(
    id: &str,
    name: &str,
    enabled: bool,
    host: &str,
    public_host: &str,
    api_key: &str,
) -> EmbyServerConfig {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "enabled": enabled,
        "host": host,
        "public_host": public_host,
        "api_key": api_key,
    }))
    .expect("valid EmbyServerConfig fixture")
}

#[test]
fn build_snapshot_cache_key_filters_inactive_and_normalizes_urls() {
    let servers = vec![
        sample_server(
            "srv-1",
            "Main",
            true,
            "http://127.0.0.1:8096/",
            "https://emby.example.com/",
            "secret-key",
        ),
        sample_server(
            "srv-disabled",
            "Off",
            false,
            "http://127.0.0.1:8097",
            "",
            "secret-key",
        ),
        sample_server(
            "srv-no-key",
            "MissingKey",
            true,
            "http://127.0.0.1:8098",
            "",
            "   ",
        ),
    ];

    let key = build_snapshot_cache_key(&servers, 16);
    assert_eq!(
        key,
        "16;srv-1|Emby|http://127.0.0.1:8096|https://emby.example.com|Main"
    );

    let mut toggled = servers.clone();
    toggled[0].server_type = crate::models::MediaServerType::Jellyfin;
    let toggled_key = build_snapshot_cache_key(&toggled, 16);
    assert_eq!(
        toggled_key,
        "16;srv-1|Jellyfin|http://127.0.0.1:8096|https://emby.example.com|Main"
    );
    assert_ne!(key, toggled_key);
}

#[test]
fn build_poster_item_maps_library_poster_tag_and_title_keys() {
    let srv = sample_server(
        "srv-1",
        "Main",
        true,
        "http://127.0.0.1:8096",
        "https://emby.example.com",
        "secret-key",
    );
    let lib_locs = vec![(
        "/media/anime".to_string(),
        "lib-anime".to_string(),
        "Anime".to_string(),
    )];
    let payload = json!({
        "Id": "42",
        "Name": "Frieren",
        "Type": "Series",
        "ProductionYear": 2023,
        "CommunityRating": 9.1,
        "RecursiveItemCount": 28,
        "DateCreated": "2026-12-01T00:00:00Z",
        "Path": "/media/anime/Frieren (2023)",
        "ImageTags": { "Primary": "abc123def" }
    });

    let (item, title_entries) = build_poster_item(
        &srv,
        "https://emby.example.com",
        "emby-uid-1",
        &lib_locs,
        &payload,
    )
    .expect("valid poster item");

    assert_eq!(item.library_id, "lib-anime");
    assert_eq!(item.library_name, "Anime");
    assert!(item.has_primary_image);
    assert_eq!(
        item.poster_url.as_deref(),
        Some("/api/emby/poster/srv-1/42?tag=abc123def")
    );
    assert_eq!(
        item.emby_web_url.as_deref(),
        Some("https://emby.example.com/web/index.html#!/item?id=42&serverId=emby-uid-1")
    );
    assert!(!title_entries.is_empty());

    let missing_id = json!({ "Name": "NoId" });
    assert!(build_poster_item(
        &srv,
        "https://emby.example.com",
        "emby-uid-1",
        &lib_locs,
        &missing_id
    )
    .is_none());

    // Malformed item IDs with traversal or query chars must be skipped.
    for bad_id in ["../etc", "42?api_key=leak", "42#frag", "id with space"] {
        let bad_payload = json!({ "Id": bad_id, "Name": "Bad" });
        assert!(
            build_poster_item(
                &srv,
                "https://emby.example.com",
                "emby-uid-1",
                &lib_locs,
                &bad_payload
            )
            .is_none(),
            "malformed item_id {bad_id} must be rejected"
        );
    }

    // Non-http(s) web_base must not produce an emby_web_url.
    let (item_no_web, _) = build_poster_item(
        &srv,
        "javascript:alert(1)",
        "emby-uid-1",
        &lib_locs,
        &payload,
    )
    .expect("item still builds without web url");
    assert!(item_no_web.emby_web_url.is_none());
}

#[tokio::test]
async fn dashboard_snapshot_respects_cancellation_and_returns_empty_without_http() {
    use super::aggregate::fetch_emby_dashboard_snapshot_cached;
    use crate::integrations::IntegrationDispatcher;

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(true);
    dispatcher.set_shutdown_rx(rx);

    let servers = vec![sample_server(
        "srv-cancel",
        "CancelEmby",
        true,
        "http://127.0.0.1:1",
        "",
        "secret-key",
    )];
    let (summaries, items, title_map) =
        fetch_emby_dashboard_snapshot_cached(&dispatcher, &servers, 16, false).await;
    assert!(summaries.is_empty());
    assert!(items.is_empty());
    assert!(title_map.is_empty());
}
