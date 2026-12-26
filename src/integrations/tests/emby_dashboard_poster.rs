use super::super::*;
use serde_json::json;
use std::time::Duration;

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
        server_type: crate::models::MediaServerType::Emby,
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
    let barrier = Arc::new(tokio::sync::Barrier::new(8));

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
                    let b = barrier.clone();
                    move || async move {
                        b.wait().await;
                        Json(json!({ "Id": uid_c, "ServerName": name_c }))
                    }
                }),
            )
            .route(
                "/emby/Items/Counts",
                get({
                    let b = barrier.clone();
                    move || async move {
                        b.wait().await;
                        Json(json!({
                            "MovieCount": movies,
                            "SeriesCount": series,
                            "EpisodeCount": episodes
                        }))
                    }
                }),
            )
            .route(
                "/emby/Library/VirtualFolders",
                get({
                    let b = barrier.clone();
                    move || async move {
                        b.wait().await;
                        Json(json!([{
                            "Name": format!("Lib-{}", idx + 1),
                            "ItemId": format!("lib-id-{}", idx + 1),
                            "Locations": [lib_loc]
                        }]))
                    }
                }),
            )
            .route(
                "/emby/Items",
                get({
                    let b = barrier.clone();
                    move || async move {
                        b.wait().await;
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
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        servers.push(EmbyServerConfig {
            server_type: crate::models::MediaServerType::Emby,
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
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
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
        server_type: crate::models::MediaServerType::Emby,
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
    let (summaries, latest_items, title_poster_map) = tokio::time::timeout(
        Duration::from_secs(5),
        dispatcher.fetch_emby_dashboard_snapshot(&servers, 10),
    )
    .await
    .expect("2 servers x 4 endpoints must run concurrently");

    for h in handles {
        h.abort();
    }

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
        server_type: crate::models::MediaServerType::Emby,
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

#[tokio::test]
async fn test_proxy_emby_poster_cached_coalesces_concurrent_requests() {
    use axum::{http::header, routing::get, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::sync::watch;

    let hits = Arc::new(AtomicUsize::new(0));
    let (entered_tx, mut entered_rx) = watch::channel(false);
    let (release_tx, release_rx) = watch::channel(false);

    let hits_srv = Arc::clone(&hits);
    let app = Router::new().route(
        "/emby/Items/item-coalesce/Images/Primary",
        get(move || {
            let hits = Arc::clone(&hits_srv);
            let entered_tx = entered_tx.clone();
            let mut release_rx = release_rx.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let _ = entered_tx.send(true);
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    release_rx.wait_for(|&released| released),
                )
                .await;
                (
                    [(header::CONTENT_TYPE, "image/webp")],
                    b"COALESCED_WEBP".to_vec(),
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let srv = EmbyServerConfig {
        id: "emby-coalesce".into(),
        name: "CoalesceEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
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
    let mut joins = Vec::new();
    for _ in 0..5 {
        let disp = dispatcher.clone();
        let srv_c = srv.clone();
        joins.push(tokio::spawn(async move {
            disp.proxy_emby_poster_cached(&srv_c, "item-coalesce", Some("tag-1"), true)
                .await
                .unwrap()
        }));
    }

    tokio::time::timeout(
        Duration::from_secs(5),
        entered_rx.wait_for(|&entered| entered),
    )
    .await
    .expect("first upstream poster request should reach mock server")
    .unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _ = release_tx.send(true);

    for j in joins {
        let (bytes, ctype) = j.await.unwrap();
        assert_eq!(bytes, b"COALESCED_WEBP");
        assert_eq!(ctype, "image/webp");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "concurrent identical poster proxy fetches must coalesce via single-flight lock"
    );

    server.abort();
}

#[tokio::test]
async fn test_proxy_emby_poster_cached_enforces_remote_cover_semaphore_limit() {
    use axum::{extract::Path as AxumPath, http::header, routing::get, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::sync::watch;

    struct InFlightGuard(Arc<AtomicUsize>);
    impl Drop for InFlightGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let total_hits = Arc::new(AtomicUsize::new(0));
    let (saturated_tx, mut saturated_rx) = watch::channel(false);
    let (release_tx, release_rx) = watch::channel(false);

    let in_flight_srv = Arc::clone(&in_flight);
    let max_in_flight_srv = Arc::clone(&max_in_flight);
    let total_hits_srv = Arc::clone(&total_hits);
    let app = Router::new().route(
        "/emby/Items/:id/Images/Primary",
        get(move |AxumPath(item_id): AxumPath<String>| {
            let in_flight = Arc::clone(&in_flight_srv);
            let max_in_flight = Arc::clone(&max_in_flight_srv);
            let total_hits = Arc::clone(&total_hits_srv);
            let saturated_tx = saturated_tx.clone();
            let mut release_rx = release_rx.clone();
            async move {
                let current = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                let _guard = InFlightGuard(in_flight);
                max_in_flight.fetch_max(current, Ordering::SeqCst);
                total_hits.fetch_add(1, Ordering::SeqCst);
                if current >= MAX_CONCURRENT_REMOTE_COVER_FETCHES {
                    let _ = saturated_tx.send(true);
                }
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    release_rx.wait_for(|&released| released),
                )
                .await;
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    format!("poster-{}", item_id).into_bytes(),
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let srv = EmbyServerConfig {
        id: "emby-sem".into(),
        name: "SemEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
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
    let total_requests = MAX_CONCURRENT_REMOTE_COVER_FETCHES + 4;
    let mut joins = Vec::with_capacity(total_requests);
    for idx in 0..total_requests {
        let disp = dispatcher.clone();
        let srv_c = srv.clone();
        let item_id = format!("item-{}", idx);
        joins.push(tokio::spawn(async move {
            let res = disp
                .proxy_emby_poster_cached(&srv_c, &item_id, None, false)
                .await
                .unwrap();
            (item_id, res)
        }));
    }

    tokio::time::timeout(
        Duration::from_secs(5),
        saturated_rx.wait_for(|&saturated| saturated),
    )
    .await
    .expect("upstream poster fetches should saturate the 6-permit semaphore")
    .unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        in_flight.load(Ordering::SeqCst),
        MAX_CONCURRENT_REMOTE_COVER_FETCHES,
        "active upstream poster requests must not exceed MAX_CONCURRENT_REMOTE_COVER_FETCHES"
    );
    let _ = release_tx.send(true);

    for j in joins {
        let (item_id, (bytes, ctype)) = j.await.unwrap();
        assert_eq!(bytes, format!("poster-{}", item_id).into_bytes());
        assert_eq!(ctype, "image/jpeg");
    }
    assert_eq!(total_hits.load(Ordering::SeqCst), total_requests);
    assert_eq!(
        max_in_flight.load(Ordering::SeqCst),
        MAX_CONCURRENT_REMOTE_COVER_FETCHES,
        "peak concurrent upstream poster requests must be capped at MAX_CONCURRENT_REMOTE_COVER_FETCHES"
    );

    server.abort();
}

fn make_test_emby_server(id: &str, name: &str, host: String) -> EmbyServerConfig {
    EmbyServerConfig {
        id: id.into(),
        name: name.into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host,
        public_host: String::new(),
        api_key: "test-key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    }
}

#[tokio::test]
async fn test_proxy_emby_poster_rejects_empty_200_and_recovers_on_retry() {
    use axum::{http::header, response::IntoResponse, routing::get, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let app = Router::new().route(
        "/emby/Items/empty-then-ok/Images/Primary",
        get(move || {
            let hits = Arc::clone(&hits_srv);
            async move {
                let attempt = hits.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    ([(header::CONTENT_TYPE, "image/jpeg")], Vec::<u8>::new()).into_response()
                } else {
                    (
                        [(header::CONTENT_TYPE, "image/jpeg")],
                        b"VALID_JPEG".to_vec(),
                    )
                        .into_response()
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let srv = make_test_emby_server("emby-empty", "EmptyPosterEmby", format!("http://{}", addr));
    let dispatcher = IntegrationDispatcher::new().unwrap();

    let first = dispatcher
        .proxy_emby_poster_cached(&srv, "empty-then-ok", Some("tag-e"), false)
        .await;
    assert!(first.is_err(), "empty 200 poster body must be rejected");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let (bytes, ctype) = dispatcher
        .proxy_emby_poster_cached(&srv, "empty-then-ok", Some("tag-e"), false)
        .await
        .expect("subsequent valid poster response should succeed");
    assert_eq!(bytes, b"VALID_JPEG");
    assert_eq!(ctype, "image/jpeg");
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    let (cached_bytes, cached_ctype) = dispatcher
        .proxy_emby_poster_cached(&srv, "empty-then-ok", Some("tag-e"), false)
        .await
        .expect("cached poster should be served without another upstream hit");
    assert_eq!(cached_bytes, b"VALID_JPEG");
    assert_eq!(cached_ctype, "image/jpeg");
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    server.abort();
}

#[tokio::test]
async fn test_dashboard_snapshot_partial_subcall_failure_and_stale_fallback() {
    use axum::{http::StatusCode, response::IntoResponse, routing::get, Json, Router};
    use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
    use std::sync::Arc;

    // Mode 0: healthy, 1: Counts 500, 2: VirtualFolders 500, 3: Items 500, 4: authentic empty library.
    let mode = Arc::new(AtomicU8::new(1));
    let counts_hits = Arc::new(AtomicUsize::new(0));

    let m_counts = Arc::clone(&mode);
    let c_hits = Arc::clone(&counts_hits);
    let m_vf = Arc::clone(&mode);
    let m_items = Arc::clone(&mode);

    let app = Router::new()
        .route(
            "/emby/System/Info",
            get(|| async { Json(json!({ "Id": "uid-partial", "ServerName": "PartialEmby" })) }),
        )
        .route(
            "/emby/Items/Counts",
            get(move || {
                let m = Arc::clone(&m_counts);
                let hits = Arc::clone(&c_hits);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    match m.load(Ordering::SeqCst) {
                        1 => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                        4 => Json(json!({
                            "MovieCount": 0,
                            "SeriesCount": 0,
                            "EpisodeCount": 0
                        }))
                        .into_response(),
                        _ => Json(json!({
                            "MovieCount": 7,
                            "SeriesCount": 3,
                            "EpisodeCount": 42
                        }))
                        .into_response(),
                    }
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(move || {
                let m = Arc::clone(&m_vf);
                async move {
                    match m.load(Ordering::SeqCst) {
                        2 => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                        4 => Json(json!([])).into_response(),
                        _ => Json(json!([{
                            "Name": "Movies",
                            "ItemId": "lib-movies",
                            "Locations": ["/media/movies"]
                        }]))
                        .into_response(),
                    }
                }
            }),
        )
        .route(
            "/emby/Items",
            get(move || {
                let m = Arc::clone(&m_items);
                async move {
                    match m.load(Ordering::SeqCst) {
                        3 => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                        4 => Json(json!({ "Items": [] })).into_response(),
                        _ => Json(json!({
                            "Items": [{
                                "Id": "m-1",
                                "Name": "Dune",
                                "Type": "Movie",
                                "ImageTags": { "Primary": "tag-dune" },
                                "Path": "/media/movies/Dune/movie.strm"
                            }]
                        }))
                        .into_response(),
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let servers = vec![make_test_emby_server(
        "emby-partial",
        "PartialEmby",
        format!("http://{}", addr),
    )];
    let dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .set_ttls_for_test(Duration::from_millis(20), Duration::from_millis(200));

    // Partial failure with cold cache must not populate dashboard_snapshot_cache.
    let (s_cold, items_cold, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(s_cold.len(), 1);
    assert_eq!(s_cold[0].movie_count, 0);
    assert_eq!(items_cold.len(), 1);
    assert!(dispatcher
        .peek_cached_emby_title_posters(&servers, 10)
        .is_none());

    // Prime cache with a complete healthy snapshot.
    mode.store(0, Ordering::SeqCst);
    let (s_ok, items_ok, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(s_ok[0].movie_count, 7);
    assert_eq!(s_ok[0].libraries.len(), 1);
    assert_eq!(items_ok.len(), 1);

    // Every partial sub-call failure past fresh TTL serves the prior complete snapshot within stale window.
    for fail_mode in [1u8, 2u8, 3u8] {
        mode.store(fail_mode, Ordering::SeqCst);
        dispatcher
            .dashboard_snapshot_cache
            .lock()
            .rewind_cached_at_for_test(Duration::from_millis(50));
        let (s_fb, items_fb, posters_fb) = dispatcher
            .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
            .await;
        assert_eq!(
            s_fb[0].movie_count, 7,
            "mode {} should fall back to stale counts",
            fail_mode
        );
        assert_eq!(
            s_fb[0].libraries.len(),
            1,
            "mode {} should preserve stale libraries",
            fail_mode
        );
        assert_eq!(
            items_fb.len(),
            1,
            "mode {} should preserve stale poster wall",
            fail_mode
        );
        assert!(
            !posters_fb.is_empty(),
            "mode {} should preserve stale title posters",
            fail_mode
        );
    }

    // Past the bounded stale window, fallback stops and degraded snapshot is returned uncached.
    mode.store(1, Ordering::SeqCst);
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .rewind_cached_at_for_test(Duration::from_millis(300));
    let (s_expired, _, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(s_expired[0].movie_count, 0);

    // Authentic empty library (all 4 endpoints return valid 200 JSON) must still be cached.
    mode.store(4, Ordering::SeqCst);
    dispatcher.dashboard_snapshot_cache.lock().clear();
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .set_ttls_for_test(Duration::from_secs(20), Duration::from_secs(300));
    let hits_before_empty = counts_hits.load(Ordering::SeqCst);
    let (s_empty_1, items_empty_1, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    let (s_empty_2, items_empty_2, _) = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(s_empty_1.len(), 1);
    assert_eq!(s_empty_1[0].movie_count, 0);
    assert!(s_empty_1[0].libraries.is_empty());
    assert!(items_empty_1.is_empty());
    assert_eq!(s_empty_2.len(), 1);
    assert!(items_empty_2.is_empty());
    assert_eq!(
        counts_hits.load(Ordering::SeqCst) - hits_before_empty,
        1,
        "authentic empty library snapshot must be cached"
    );

    server.abort();
}

#[tokio::test]
async fn test_dashboard_snapshot_cached_coalesces_concurrent_misses() {
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::sync::watch;

    let info_hits = Arc::new(AtomicUsize::new(0));
    let counts_hits = Arc::new(AtomicUsize::new(0));
    let (entered_tx, mut entered_rx) = watch::channel(false);
    let (release_tx, release_rx) = watch::channel(false);

    let info_hits_srv = Arc::clone(&info_hits);
    let counts_hits_srv = Arc::clone(&counts_hits);
    let app = Router::new()
        .route(
            "/emby/System/Info",
            get(move || {
                let hits = Arc::clone(&info_hits_srv);
                let entered_tx = entered_tx.clone();
                let mut release_rx = release_rx.clone();
                async move {
                    let call = hits.fetch_add(1, Ordering::SeqCst);
                    if call >= 1 {
                        let _ = entered_tx.send(true);
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            release_rx.wait_for(|&released| released),
                        )
                        .await;
                    }
                    Json(json!({ "Id": "uid-sf", "ServerName": "SingleflightEmby" }))
                }
            }),
        )
        .route(
            "/emby/Items/Counts",
            get(move || {
                let hits = Arc::clone(&counts_hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "MovieCount": 12, "SeriesCount": 4, "EpisodeCount": 88 }))
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async {
                Json(json!([{ "Name": "Anime", "ItemId": "lib-1", "Locations": ["/media/anime"] }]))
            }),
        )
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [{
                        "Id": "sf-1",
                        "Name": "Singleflight Show",
                        "Type": "Series",
                        "ImageTags": { "Primary": "sf-tag" }
                    }]
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let servers = vec![make_test_emby_server(
        "emby-sf",
        "SingleflightEmby",
        format!("http://{}", addr),
    )];
    let dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .set_ttls_for_test(Duration::from_millis(20), Duration::from_secs(300));

    // Prime then expire cache so concurrent callers race on an expired entry.
    let _ = dispatcher
        .fetch_emby_dashboard_snapshot_cached(&servers, 10, false)
        .await;
    assert_eq!(counts_hits.load(Ordering::SeqCst), 1);
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .rewind_cached_at_for_test(Duration::from_millis(50));

    let mut joins = Vec::new();
    for _ in 0..5 {
        let disp = dispatcher.clone();
        let srvs = servers.clone();
        joins.push(tokio::spawn(async move {
            disp.fetch_emby_dashboard_snapshot_cached(&srvs, 10, false)
                .await
        }));
    }

    tokio::time::timeout(
        Duration::from_secs(5),
        entered_rx.wait_for(|&entered| entered),
    )
    .await
    .expect("first refresh request should reach mock Emby")
    .unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _ = release_tx.send(true);

    for j in joins {
        let (summaries, items, _) = j.await.unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].movie_count, 12);
        assert_eq!(items.len(), 1);
    }
    assert_eq!(
        counts_hits.load(Ordering::SeqCst),
        2,
        "concurrent expired dashboard snapshot misses must coalesce into one upstream refresh"
    );

    server.abort();
}

#[tokio::test]
async fn test_image_helpers_drain_non_2xx_and_classify_chunk_errors() {
    use axum::{http::StatusCode, response::IntoResponse, routing::get, Router};
    use tokio::io::AsyncWriteExt;

    let err_app = Router::new()
        .route(
            "/emby/Items/:id/Images/Primary",
            get(|| async { (StatusCode::BAD_GATEWAY, "upstream error body").into_response() }),
        )
        .route(
            "/emby/Items/:id/Images/Thumb",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "thumb error body").into_response() }),
        )
        .route(
            "/remote/fail.jpg",
            get(|| async {
                (StatusCode::INTERNAL_SERVER_ERROR, "remote error body").into_response()
            }),
        );

    let err_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_addr = err_listener.local_addr().unwrap();
    let err_server = tokio::spawn(async move {
        let _ = axum::serve(err_listener, err_app).await;
    });

    // Raw TCP server that sends HTTP 200 headers with Content-Length: 1024 and drops mid-stream.
    let trunc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let trunc_addr = trunc_listener.local_addr().unwrap();
    let trunc_server = tokio::spawn(async move {
        if let Ok((mut stream, _)) = trunc_listener.accept().await {
            let mut req_buf = [0u8; 1024];
            let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut req_buf).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 1024\r\n\r\npartial",
                )
                .await;
            let _ = stream.shutdown().await;
        }
    });

    let srv = make_test_emby_server("emby-err", "ErrEmby", format!("http://{}", err_addr));
    let dispatcher = IntegrationDispatcher::new().unwrap();

    assert!(dispatcher
        .proxy_emby_poster_cached(&srv, "bad-1", None, false)
        .await
        .is_err());
    assert!(
        emby_dashboard::proxy_emby_image_variant(&dispatcher, &srv, "bad-1", "Thumb", 320, 80)
            .await
            .is_err()
    );
    assert!(emby_dashboard::fetch_cached_image_url_unlocked(
        &dispatcher,
        &dispatcher.lan_client,
        http::IntegrationTarget::Tmdb,
        "non2xx-key",
        &format!("http://{}/remote/fail.jpg", err_addr),
    )
    .await
    .is_err());

    let trunc_err = emby_dashboard::fetch_cached_image_url_unlocked(
        &dispatcher,
        &dispatcher.lan_client,
        http::IntegrationTarget::Tmdb,
        "trunc-key",
        &format!("http://{}/truncated.jpg", trunc_addr),
    )
    .await
    .expect_err("truncated image stream must fail");
    let req_err = trunc_err
        .downcast_ref::<reqwest::Error>()
        .expect("mid-stream chunk failure should preserve reqwest::Error");
    assert_eq!(
        http::classify_reqwest_error(req_err),
        http::IntegrationOutcome::Network
    );

    err_server.abort();
    trunc_server.abort();
}

#[tokio::test]
async fn test_dashboard_malformed_json_empty_servers_and_poster_error_not_cached() {
    use axum::{
        http::{header, StatusCode},
        response::IntoResponse,
        routing::get,
        Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // Validate poster tag boundary cases
    assert!(IntegrationDispatcher::is_valid_poster_tag("a"));
    assert!(IntegrationDispatcher::is_valid_poster_tag("abc_123-XYZ"));
    assert!(IntegrationDispatcher::is_valid_poster_tag(&"a".repeat(128)));
    for bad_tag in [
        "",
        " ",
        "abc.0",
        "../secret",
        "tag with space",
        "tag?x=1",
        "tag/sub",
        &"a".repeat(129),
    ] {
        assert!(
            !IntegrationDispatcher::is_valid_poster_tag(bad_tag),
            "expected tag {:?} to be rejected",
            bad_tag
        );
    }

    let poster_hits = Arc::new(AtomicUsize::new(0));
    let ph = Arc::clone(&poster_hits);

    let app = Router::new()
        .route(
            "/emby/System/Info",
            get(|| async { (StatusCode::OK, "{malformed-json") }),
        )
        .route(
            "/emby/Items/Counts",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/emby/Items",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/emby/Items/flaky-poster/Images/Primary",
            get(move || {
                let hits = Arc::clone(&ph);
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        StatusCode::NOT_FOUND.into_response()
                    } else if n == 1 {
                        StatusCode::INTERNAL_SERVER_ERROR.into_response()
                    } else {
                        ([(header::CONTENT_TYPE, "image/png")], b"PNG_OK".to_vec()).into_response()
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Empty server list returns empty dashboard snapshot without error
    let (empty_summaries, empty_items, empty_map) =
        dispatcher.fetch_emby_dashboard_snapshot(&[], 10).await;
    assert!(empty_summaries.is_empty());
    assert!(empty_items.is_empty());
    assert!(empty_map.is_empty());

    // Server returning malformed JSON on System/Info is skipped cleanly
    let bad_srv = make_test_emby_server("emby-bad-json", "BadJsonEmby", format!("http://{}", addr));
    let (bad_summaries, bad_items, bad_map) = dispatcher
        .fetch_emby_dashboard_snapshot(std::slice::from_ref(&bad_srv), 10)
        .await;
    assert!(bad_summaries.is_empty());
    assert!(bad_items.is_empty());
    assert!(bad_map.is_empty());

    // HTTP 404 and 500 poster responses must fail and must NOT poison the poster cache
    assert!(dispatcher
        .proxy_emby_poster_cached(&bad_srv, "flaky-poster", Some("tag-1"), false)
        .await
        .is_err());
    assert!(dispatcher
        .proxy_emby_poster_cached(&bad_srv, "flaky-poster", Some("tag-1"), false)
        .await
        .is_err());
    let (bytes, ct) = dispatcher
        .proxy_emby_poster_cached(&bad_srv, "flaky-poster", Some("tag-1"), false)
        .await
        .expect("poster fetch should succeed once upstream recovers");
    assert_eq!(bytes, b"PNG_OK");
    assert_eq!(ct, "image/png");
    assert_eq!(poster_hits.load(Ordering::SeqCst), 3);

    // Subsequent fetch is served from cache
    let (cached_bytes, cached_ct) = dispatcher
        .proxy_emby_poster_cached(&bad_srv, "flaky-poster", Some("tag-1"), false)
        .await
        .expect("cached poster should succeed");
    assert_eq!(cached_bytes, b"PNG_OK");
    assert_eq!(cached_ct, "image/png");
    assert_eq!(poster_hits.load(Ordering::SeqCst), 3);
}
