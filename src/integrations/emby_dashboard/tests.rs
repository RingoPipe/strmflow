use super::snapshot::dedup_poster_wall_items;
use crate::models::EmbyPosterItem;

fn make_item(id: &str, name: &str, item_type: &str, has_img: bool) -> EmbyPosterItem {
    EmbyPosterItem {
        server_id: "srv1".into(),
        server_name: "Emby".into(),
        emby_server_uid: "uid".into(),
        item_id: id.into(),
        name: name.into(),
        item_type: item_type.into(),
        year: Some(2020),
        rating: Some(8.3),
        child_count: Some(12),
        library_id: "lib1".into(),
        library_name: "国漫".into(),
        date_created: "2026-12-15T00:00:00Z".into(),
        has_primary_image: has_img,
        poster_url: has_img.then(|| format!("/api/emby/poster/srv1/{}", id)),
        emby_web_url: None,
    }
}

#[test]
fn dedup_keeps_newest_and_upgrades_missing_poster() {
    let items = vec![
        make_item("new-1", "武神主宰", "Series", false),
        make_item("other-1", "永夜之王", "Series", true),
        make_item("old-2", "武神主宰 (2020)", "Series", true),
        make_item("old-3", "武神主宰", "Series", true),
        make_item("movie-1", "武神主宰", "Movie", true),
    ];
    let deduped = dedup_poster_wall_items(items);
    assert_eq!(deduped.len(), 3);
    assert_eq!(deduped[0].item_id, "new-1");
    assert!(deduped[0].has_primary_image);
    assert_eq!(
        deduped[0].poster_url.as_deref(),
        Some("/api/emby/poster/srv1/old-2")
    );
    assert_eq!(deduped[1].item_id, "other-1");
    assert_eq!(deduped[2].item_id, "movie-1");
}

#[test]
fn formatting_helpers_handle_boundaries_and_normalization() {
    use super::formatting::{
        is_valid_poster_tag, normalize_media_title_key, parse_virtual_folders,
    };
    use serde_json::json;

    assert!(!is_valid_poster_tag(""));
    assert!(is_valid_poster_tag(&"a".repeat(128)));
    assert!(!is_valid_poster_tag(&"a".repeat(129)));
    assert!(!is_valid_poster_tag("bad/tag"));

    assert_eq!(normalize_media_title_key("Frieren (2023)"), "frieren");
    assert_eq!(normalize_media_title_key("Frieren (OVA)"), "frieren(ova)");
    assert_eq!(
        normalize_media_title_key("  【测试】：番剧·第一季！ "),
        "测试番剧第一季"
    );

    let (libs, loc_pairs) = parse_virtual_folders(vec![
        json!({
            "Name": "Movies",
            "ItemId": "lib-m",
            "Locations": ["/media/movies/", "/media/4k/"]
        }),
        json!({}),
    ]);
    assert_eq!(libs.len(), 2);
    assert_eq!(libs[0].name, "Movies");
    assert_eq!(libs[1].name, "");
    assert_eq!(
        loc_pairs,
        vec![
            (
                "/media/movies".to_string(),
                "lib-m".to_string(),
                "Movies".to_string()
            ),
            (
                "/media/4k".to_string(),
                "lib-m".to_string(),
                "Movies".to_string()
            ),
        ]
    );
}

#[test]
fn emby_poster_cache_eviction_oversize_guard_and_clear() {
    use super::cache::EmbyPosterCache;

    let mut cache = EmbyPosterCache::default();

    // Entries larger than half of MAX_POSTER_CACHE_BYTES (8 MiB) are rejected.
    let huge = vec![0u8; 8 * 1024 * 1024 + 1];
    cache.insert("too-big".to_string(), huge, "image/jpeg");
    assert!(cache.get_fresh("too-big").is_none());

    // LRU eviction by entry count (> 256) keeps recently touched entry.
    for i in 0..256 {
        cache.insert(format!("k-{}", i), vec![i as u8], "image/png");
    }
    assert!(cache.get_fresh("k-0").is_some());
    cache.insert("k-256".to_string(), vec![9], "image/png");
    assert!(cache.get_fresh("k-0").is_some(), "k-0 was promoted as MRU");
    assert!(
        cache.get_fresh("k-1").is_none(),
        "k-1 should be evicted as LRU"
    );

    // Clear resets cache completely.
    cache.clear();
    assert!(cache.get_fresh("k-0").is_none());
    assert!(cache.get_fresh("k-256").is_none());

    // Byte-budget eviction (> 16 MiB) evicts oldest entries.
    let chunk = vec![1u8; 6 * 1024 * 1024];
    cache.insert("b1".to_string(), chunk.clone(), "image/jpeg");
    cache.insert("b2".to_string(), chunk.clone(), "image/jpeg");
    cache.insert("b3".to_string(), chunk, "image/jpeg");
    assert!(cache.get_fresh("b1").is_none());
    assert!(cache.get_fresh("b2").is_some());
    assert!(cache.get_fresh("b3").is_some());
}

#[test]
fn dashboard_snapshot_cache_ttl_stale_fallback_and_lock_pruning() {
    use super::cache::DashboardSnapshotCache;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    let mut cache = DashboardSnapshotCache::default();
    cache.set_ttls_for_test(Duration::from_secs(10), Duration::from_secs(30));

    let sample = (
        Vec::new(),
        vec![make_item("1", "Show", "Series", true)],
        HashMap::new(),
    );
    cache.put("key-a".to_string(), sample);

    assert!(cache.get_fresh("key-b").is_none());
    assert!(cache.get_stale("key-b").is_none());
    assert!(cache.get_fresh("key-a").is_some());

    cache.rewind_cached_at_for_test(Duration::from_secs(15));
    assert!(cache.get_fresh("key-a").is_none());
    assert!(cache.get_stale("key-a").is_some());

    cache.rewind_cached_at_for_test(Duration::from_secs(40));
    assert!(cache.get_stale("key-a").is_none());

    // Lock pruning retains active locks and drops idle ones.
    let active_lock = cache.get_fetch_lock("active");
    for i in 0..35 {
        let _ = cache.get_fetch_lock(&format!("idle-{}", i));
    }
    let same_active = cache.get_fetch_lock("active");
    assert!(Arc::ptr_eq(&active_lock, &same_active));

    cache.clear();
    let after_clear = cache.get_fetch_lock("active");
    assert!(Arc::ptr_eq(&active_lock, &after_clear));
}

#[tokio::test]
async fn poster_proxy_image_variant_and_remote_cover_error_paths() {
    use super::poster_proxy::{fetch_cached_image_url, proxy_emby_image_variant};
    use crate::integrations::http::IntegrationTarget;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{EmbyServerConfig, MediaServerType};
    use axum::{
        body::Body,
        http::{header, StatusCode},
        response::{IntoResponse, Response},
        routing::get,
        Router,
    };

    let app = Router::new()
        .route(
            "/emby/Items/ok-1/Images/Backdrop/0",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    b"BACKDROP_OK".to_vec(),
                )
                    .into_response()
            }),
        )
        .route(
            "/emby/Items/err-500/Images/Thumb",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/remote/avif",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/avif")],
                    b"AVIF_BYTES".to_vec(),
                )
                    .into_response()
            }),
        )
        .route(
            "/remote/multi-ct",
            get(|| async {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/jpeg")
                    .header(header::CONTENT_TYPE, "image/png")
                    .body(Body::from(b"IMG".to_vec()))
                    .unwrap()
            }),
        )
        .route(
            "/remote/ok",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/webp")],
                    b"REMOTE_WEBP".to_vec(),
                )
                    .into_response()
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "srv-v".into(),
        name: "VariantEmby".into(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    // Invalid item ID and unsupported variant are rejected before HTTP.
    assert!(
        proxy_emby_image_variant(&dispatcher, &srv, "../bad", "Primary", 320, 80)
            .await
            .is_err()
    );
    assert!(
        proxy_emby_image_variant(&dispatcher, &srv, "ok-1", "Logo", 320, 80)
            .await
            .is_err()
    );
    assert!(
        proxy_emby_image_variant(&dispatcher, &srv, "err-500", "Thumb", 320, 80)
            .await
            .is_err()
    );

    let (bd, ct) = proxy_emby_image_variant(&dispatcher, &srv, "ok-1", "Backdrop/0", 640, 85)
        .await
        .expect("backdrop variant should succeed");
    assert_eq!(bd, b"BACKDROP_OK");
    assert_eq!(ct, "image/jpeg");

    // Remote cover rejects image/avif and duplicate Content-Type headers.
    let err_avif = fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::Emby,
        "remote-avif",
        &format!("http://{}/remote/avif", addr),
    )
    .await
    .unwrap_err();
    assert!(err_avif.to_string().contains("image/avif"));

    let err_multi = fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::Emby,
        "remote-multi",
        &format!("http://{}/remote/multi-ct", addr),
    )
    .await
    .unwrap_err();
    assert!(err_multi.to_string().contains("多个 Content-Type"));

    let (ok_bytes, ok_ct) = fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::Emby,
        "remote-ok",
        &format!("http://{}/remote/ok", addr),
    )
    .await
    .expect("remote webp should succeed");
    assert_eq!(ok_bytes, b"REMOTE_WEBP");
    assert_eq!(ok_ct, "image/webp");

    // Oversized item_id (> 128 chars) must be rejected before issuing HTTP requests.
    let long_id = "a".repeat(129);
    assert!(
        proxy_emby_image_variant(&dispatcher, &srv, &long_id, "Primary", 320, 80)
            .await
            .is_err()
    );

    // Oversized untrusted Content-Type header must be truncated in the error message.
    let huge_ct = format!("text/html; {}", "x".repeat(300));
    let ct_err = super::formatting::validate_poster_content_type(Some(&huge_ct))
        .unwrap_err()
        .to_string();
    assert!(
        ct_err.len() < 160,
        "error message should stay bounded: {ct_err}"
    );

    handle.abort();
}

#[tokio::test]
async fn poster_proxy_enforces_post_redirect_ssrf_redaction_timeout_and_cancellation() {
    use super::formatting::{normalize_media_title_key, validate_poster_content_type};
    use super::poster_proxy::{
        fetch_cached_image_url, fetch_cached_image_url_unlocked, proxy_emby_image_variant,
        proxy_emby_poster,
    };
    use crate::integrations::http::IntegrationTarget;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{EmbyServerConfig, MediaServerType};
    use axum::{
        http::{header, StatusCode},
        response::{IntoResponse, Redirect},
        routing::get,
        Router,
    };
    use std::sync::Arc;
    use tokio::sync::Notify;

    let gate = Arc::new(Notify::new());
    let gate_srv = Arc::clone(&gate);

    let app = Router::new()
        .route(
            "/redirect-to-loopback",
            get(|| async { Redirect::temporary("/final-img") }),
        )
        .route(
            "/final-img",
            get(|| async {
                ([(header::CONTENT_TYPE, "image/jpeg")], b"OK".to_vec()).into_response()
            }),
        )
        .route(
            "/slow-img",
            get(move || {
                let gate = Arc::clone(&gate_srv);
                async move {
                    gate.notified().await;
                    ([(header::CONTENT_TYPE, "image/jpeg")], b"LATE".to_vec()).into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Control characters in untrusted Content-Type must be sanitized out of error messages.
    let ctrl_err = validate_poster_content_type(Some("text/html\r\n\x1b[31mInjected"))
        .unwrap_err()
        .to_string();
    assert!(!ctrl_err.contains('\r'));
    assert!(!ctrl_err.contains('\n'));
    assert!(!ctrl_err.contains('\x1b'));

    // Single-character ASCII title with trailing year is normalized without emptying bare "(2023)".
    assert_eq!(normalize_media_title_key("A(2023)"), "a");
    assert_eq!(normalize_media_title_key("(2023)"), "(2023)");

    // Post-redirect SSRF: a plain client without custom redirect policy is still blocked
    // when the final redirected URL violates the live outbound policy.
    let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    let plain_client = reqwest::Client::new();
    let blocked_err = fetch_cached_image_url_unlocked(
        &dispatcher,
        &plain_client,
        IntegrationTarget::Tmdb,
        "ssrf-redirect",
        &format!("http://{}/redirect-to-loopback", addr),
    )
    .await
    .unwrap_err();
    assert!(!blocked_err.to_string().is_empty());

    // Emby API key must never leak in error messages from poster proxy calls.
    let secret_key = "emby/secret+token=42";
    let srv = EmbyServerConfig {
        id: "srv-sec".into(),
        name: "SecEmby".into(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: secret_key.into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let policy_err = proxy_emby_poster(&dispatcher, &srv, "item-1")
        .await
        .unwrap_err()
        .to_string();
    assert!(!policy_err.contains(secret_key));

    // Unsupported variant with control chars is sanitized and bounded.
    let bad_var = format!("Bad\x1b\n{}", "v".repeat(200));
    let var_err = proxy_emby_image_variant(&dispatcher, &srv, "item-1", &bad_var, 0, 999)
        .await
        .unwrap_err()
        .to_string();
    assert!(!var_err.contains('\x1b'));
    assert!(!var_err.contains('\n'));
    assert!(var_err.len() < 160);

    // Shutdown cancellation short-circuits remote image and Emby poster fetches immediately.
    let dispatcher_cancel = IntegrationDispatcher::new().unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(true);
    dispatcher_cancel.set_shutdown_rx(rx);
    let cancel_remote = fetch_cached_image_url(
        &dispatcher_cancel,
        &dispatcher_cancel.lan_client,
        IntegrationTarget::Emby,
        "cancel-remote",
        &format!("http://{}/slow-img", addr),
    )
    .await
    .unwrap_err();
    assert!(cancel_remote.to_string().contains("已取消"));

    let cancel_emby = proxy_emby_poster(&dispatcher_cancel, &srv, "item-cancel")
        .await
        .unwrap_err();
    assert!(cancel_emby.to_string().contains("已取消"));

    let _ = StatusCode::OK;
    gate.notify_waiters();
    handle.abort();
}
