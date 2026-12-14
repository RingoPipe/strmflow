use super::super::*;
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn test_validate_poster_content_type_allowlist() {
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/jpeg")).unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/png")).unwrap(),
        "image/png"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/webp")).unwrap(),
        "image/webp"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/gif")).unwrap(),
        "image/gif"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/avif")).unwrap(),
        "image/avif"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("IMAGE/JPEG; charset=binary"))
            .unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("  image/png ; foo=bar "))
            .unwrap(),
        "image/png"
    );

    for rejected in [
        None,
        Some(""),
        Some("text/html"),
        Some("text/html; charset=utf-8"),
        Some("image/svg+xml"),
        Some("image/svg+xml; charset=utf-8"),
        Some("application/javascript"),
        Some("application/octet-stream"),
        Some("image/jpeg, text/html"),
    ] {
        assert!(
            IntegrationDispatcher::validate_poster_content_type(rejected).is_err(),
            "expected {:?} to be rejected",
            rejected
        );
    }
}

#[tokio::test]
async fn test_proxy_emby_poster_mime_validation_and_size_caps() {
    use axum::{
        body::Body,
        extract::Path as AxumPath,
        http::{header, StatusCode},
        response::{IntoResponse, Response},
        routing::get,
        Router,
    };
    use std::convert::Infallible;

    async fn stub_poster(AxumPath(item_id): AxumPath<String>) -> Response {
        match item_id.as_str() {
            "jpeg" => (
                [(header::CONTENT_TYPE, "image/jpeg; charset=binary")],
                b"jpeg-bytes".to_vec(),
            )
                .into_response(),
            "png" => ([(header::CONTENT_TYPE, "image/png")], b"png-bytes".to_vec()).into_response(),
            "webp" => (
                [(header::CONTENT_TYPE, "image/webp")],
                b"webp-bytes".to_vec(),
            )
                .into_response(),
            "gif" => ([(header::CONTENT_TYPE, "image/gif")], b"gif-bytes".to_vec()).into_response(),
            "avif" => (
                [(header::CONTENT_TYPE, "image/avif")],
                b"avif-bytes".to_vec(),
            )
                .into_response(),
            "html" => (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                r#"<div data-marker="inert">canary</div>"#,
            )
                .into_response(),
            "svg" => (
                [(header::CONTENT_TYPE, "image/svg+xml")],
                "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            )
                .into_response(),
            "missing_ct" => Response::builder()
                .status(StatusCode::OK)
                .body(Body::from(b"raw-bytes".to_vec()))
                .unwrap(),
            "oversized_cl" => (
                [(header::CONTENT_TYPE, "image/jpeg")],
                vec![0xABu8; IntegrationDispatcher::MAX_EMBY_POSTER_BYTES + 1],
            )
                .into_response(),
            "oversized_chunked" => {
                let chunk_size = 64 * 1024;
                let total_chunks = (IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size) + 2;
                let chunks =
                    (0..total_chunks).map(move |_| Ok::<_, Infallible>(vec![0xCDu8; chunk_size]));
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .body(Body::from_stream(futures::stream::iter(chunks)))
                    .unwrap()
            }
            "exact_cap" => {
                let chunk_size = 64 * 1024;
                let total_chunks = IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size;
                let chunks =
                    (0..total_chunks).map(move |_| Ok::<_, Infallible>(vec![0xEFu8; chunk_size]));
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/jpeg")
                    .body(Body::from_stream(futures::stream::iter(chunks)))
                    .unwrap()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    let stub_app = Router::new().route("/emby/Items/:item_id/Images/Primary", get(stub_poster));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, stub_app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-test".into(),
        name: "Stub Emby".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    for (item_id, expected_ct, expected_body) in [
        ("jpeg", "image/jpeg", b"jpeg-bytes".as_slice()),
        ("png", "image/png", b"png-bytes".as_slice()),
        ("webp", "image/webp", b"webp-bytes".as_slice()),
        ("gif", "image/gif", b"gif-bytes".as_slice()),
        ("avif", "image/avif", b"avif-bytes".as_slice()),
    ] {
        let (body, ctype) = dispatcher
            .proxy_emby_poster(&srv, item_id)
            .await
            .unwrap_or_else(|e| panic!("expected {} to succeed, got {:?}", item_id, e));
        assert_eq!(ctype, expected_ct);
        assert_eq!(body.as_slice(), expected_body);
    }

    let (exact_body, exact_ct) = dispatcher
        .proxy_emby_poster(&srv, "exact_cap")
        .await
        .expect("exact cap should succeed");
    assert_eq!(exact_ct, "image/jpeg");
    assert_eq!(
        exact_body.len(),
        IntegrationDispatcher::MAX_EMBY_POSTER_BYTES
    );

    for rejected_id in [
        "html",
        "svg",
        "missing_ct",
        "oversized_cl",
        "oversized_chunked",
    ] {
        assert!(
            dispatcher
                .proxy_emby_poster(&srv, rejected_id)
                .await
                .is_err(),
            "expected {} to be rejected",
            rejected_id
        );
    }
}

#[tokio::test]
async fn test_fetch_emby_dashboard_snapshot_concurrent_and_deterministic() {
    use axum::{http::StatusCode, routing::get, Json, Router};

    let mut servers = Vec::new();
    let mut handles = Vec::new();

    for (idx, (uid, movies, series, episodes, shared_id, unique_title)) in [
        ("uid-1", 10, 5, 50, "s1-shared", "Alpha Show"),
        ("uid-2", 20, 8, 80, "s2-shared", "Beta Show"),
    ]
    .into_iter()
    .enumerate()
    {
        let uid_s = uid.to_string();
        let shared_id_s = shared_id.to_string();
        let unique_title_s = unique_title.to_string();
        let srv_label = format!("Emby-{}", idx + 1);
        let lib_loc = format!("/media/lib{}", idx + 1);
        let lib_loc_items = lib_loc.clone();

        let app = Router::new()
            .route(
                "/emby/System/Info",
                get({
                    let uid_c = uid_s.clone();
                    let name_c = srv_label.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Json(json!({ "Id": uid_c, "ServerName": name_c }))
                    }
                }),
            )
            .route(
                "/emby/Items/Counts",
                get(move || async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Json(json!({
                        "MovieCount": movies,
                        "SeriesCount": series,
                        "EpisodeCount": episodes
                    }))
                }),
            )
            .route(
                "/emby/Library/VirtualFolders",
                get(move || async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Json(json!([{
                        "Name": format!("Lib-{}", idx + 1),
                        "ItemId": format!("lib-id-{}", idx + 1),
                        "Locations": [lib_loc]
                    }]))
                }),
            )
            .route(
                "/emby/Items",
                get(move || async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    Json(json!({
                        "Items": [
                            {
                                "Id": shared_id_s,
                                "Name": "Shared Movie (2025)",
                                "Type": "Movie",
                                "ProductionYear": 2025,
                                "ImageTags": { "Primary": "tag1" },
                                "Path": format!("{}/Shared Movie (2025)/movie.strm", lib_loc_items)
                            },
                            {
                                "Id": format!("u-{}", idx + 1),
                                "Name": unique_title_s,
                                "Type": "Series",
                                "ProductionYear": 2026,
                                "ImageTags": { "Primary": "tag2" },
                                "Path": format!("{}/{}", lib_loc_items, unique_title_s)
                            }
                        ]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        servers.push(EmbyServerConfig {
            id: format!("emby-{}", idx + 1),
            name: format!("Emby-{}", idx + 1),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "test-key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            time_delay: 0,
            path_mappings: vec![],
        });
    }

    // Add a 3rd server where System/Info fails (500) to verify partial failure isolation
    let failing_app = Router::new()
        .route(
            "/emby/System/Info",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                StatusCode::INTERNAL_SERVER_ERROR
            }),
        )
        .route(
            "/emby/Items/Counts",
            get(|| async { Json(json!({ "MovieCount": 999 })) }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async { Json(json!([])) }),
        )
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [] })) }),
        );
    let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fail_addr = fail_listener.local_addr().unwrap();
    handles.push(tokio::spawn(async move {
        let _ = axum::serve(fail_listener, failing_app).await;
    }));
    servers.push(EmbyServerConfig {
        id: "emby-fail".into(),
        name: "Emby-Fail".into(),
        enabled: true,
        host: format!("http://{}", fail_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let t0 = Instant::now();
    let (summaries, latest_items, title_poster_map) =
        dispatcher.fetch_emby_dashboard_snapshot(&servers, 10).await;
    let elapsed = t0.elapsed();

    for h in handles {
        h.abort();
    }

    assert!(
        elapsed < Duration::from_millis(250),
        "2 servers x 4 endpoints (100ms each) must run concurrently (<250ms), took {:?}",
        elapsed
    );
    assert_eq!(summaries.len(), 2, "failing server must be skipped");
    assert_eq!(summaries[0].server_id, "emby-1");
    assert_eq!(summaries[0].movie_count, 10);
    assert_eq!(summaries[0].libraries.len(), 1);
    assert_eq!(summaries[1].server_id, "emby-2");
    assert_eq!(summaries[1].movie_count, 20);

    assert_eq!(latest_items.len(), 4);
    assert_eq!(latest_items[0].server_id, "emby-1");
    assert_eq!(latest_items[0].library_name, "Lib-1");
    assert_eq!(latest_items[2].server_id, "emby-2");
    assert_eq!(latest_items[2].library_name, "Lib-2");

    // Deterministic first-server-wins precedence for shared title
    let shared_key = IntegrationDispatcher::normalize_media_title_key("Shared Movie (2025)");
    assert_eq!(
        title_poster_map.get(&shared_key).map(|(p, _)| p.as_str()),
        Some("/api/emby/poster/emby-1/s1-shared?tag=tag1")
    );
    let beta_key = IntegrationDispatcher::normalize_media_title_key("Beta Show");
    assert_eq!(
        title_poster_map.get(&beta_key).map(|(p, _)| p.as_str()),
        Some("/api/emby/poster/emby-2/u-2?tag=tag2")
    );
}

#[tokio::test]
async fn test_poster_webp_lru_and_dashboard_snapshot_cache() {
    use axum::{
        extract::{Query, Request},
        http::header,
        response::IntoResponse,
        routing::get,
        Json, Router,
    };
    use std::collections::HashMap;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let poster_hits = Arc::new(AtomicUsize::new(0));
    let snapshot_hits = Arc::new(AtomicUsize::new(0));
    let seen_webp = Arc::new(AtomicUsize::new(0));

    let ph = poster_hits.clone();
    let sw = seen_webp.clone();
    let sh = snapshot_hits.clone();

    let app = Router::new()
        .route(
            "/emby/System/Info",
            get(|| async { Json(json!({ "Id": "srv-cache", "ServerName": "CacheEmby" })) }),
        )
        .route(
            "/emby/Items/Counts",
            get(move || {
                let c = sh.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "MovieCount": 1, "SeriesCount": 2, "EpisodeCount": 3 }))
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async {
                Json(json!([
                    { "ItemId": "lib-1", "Name": "Anime", "CollectionType": "tvshows" }
                ]))
            }),
        )
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [
                        {
                            "Id": "item-1",
                            "Name": "Frieren",
                            "Type": "Series",
                            "ImageTags": { "Primary": "abc123" }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/emby/Items/:id/Images/Primary",
            get(
                move |Query(q): Query<HashMap<String, String>>, _req: Request| {
                    let c = ph.clone();
                    let w = sw.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        if q.get("format").map(String::as_str) == Some("webp")
                            && q.get("maxWidth").map(String::as_str) == Some("240")
                            && q.get("tag").map(String::as_str) == Some("abc123")
                        {
                            w.fetch_add(1, Ordering::SeqCst);
                        }
                        ([(header::CONTENT_TYPE, "image/webp")], b"RIFFWEBP".to_vec())
                            .into_response()
                    }
                },
            ),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let srv = EmbyServerConfig {
        id: "emby-cache".into(),
        name: "CacheEmby".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let (b1, ct1) = dispatcher
        .proxy_emby_poster_cached(&srv, "item-1", Some("abc123"), true)
        .await
        .unwrap();
    let (b2, ct2) = dispatcher
        .proxy_emby_poster_cached(&srv, "item-1", Some("abc123"), true)
        .await
        .unwrap();
    assert_eq!(b1, b"RIFFWEBP");
    assert_eq!(b2, b"RIFFWEBP");
    assert_eq!(ct1, "image/webp");
    assert_eq!(ct2, "image/webp");
    assert_eq!(poster_hits.load(Ordering::SeqCst), 1);
    assert_eq!(seen_webp.load(Ordering::SeqCst), 1);

    let servers = vec![srv];
    let (_s1, items1, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(items1.len(), 1);
    assert_eq!(
        items1[0].poster_url.as_deref(),
        Some("/api/emby/poster/emby-cache/item-1?tag=abc123")
    );
    assert_eq!(snapshot_hits.load(Ordering::SeqCst), 1);

    // Second call within TTL hits memory cache without calling Emby again
    let _ = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(snapshot_hits.load(Ordering::SeqCst), 1);

    // Force refresh bypasses the snapshot cache
    let _ = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, true)
        .await;
    assert_eq!(snapshot_hits.load(Ordering::SeqCst), 2);

    assert!(IntegrationDispatcher::is_valid_poster_tag("abc_123-XYZ"));
    assert!(!IntegrationDispatcher::is_valid_poster_tag("../bad"));

    handle.abort();
}
