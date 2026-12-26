use super::super::*;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test]
async fn test_emby_server_info_libraries_and_error_handling() {
    use axum::{extract::Query, http::StatusCode, routing::get, Json, Router};
    use std::sync::atomic::{AtomicBool, Ordering};

    let seen_key = Arc::new(Mutex::new(String::new()));
    let fail_info = Arc::new(AtomicBool::new(false));

    let app = Router::new()
        .route(
            "/emby/System/Info",
            get({
                let sk = seen_key.clone();
                let fi = fail_info.clone();
                move |Query(q): Query<HashMap<String, String>>| async move {
                    *sk.lock() = q.get("api_key").cloned().unwrap_or_default();
                    if fi.load(Ordering::SeqCst) {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "error": "bad key" })),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "ServerName": "LivingRoom-Emby",
                            "Version": "4.8.10.0",
                            "OperatingSystemDisplayName": "Linux"
                        })),
                    )
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async {
                Json(json!([
                    {
                        "Name": "Anime",
                        "ItemId": "lib-anime",
                        "Locations": ["/media/anime", "/media/anime2"]
                    }
                ]))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut srv = EmbyServerConfig {
        id: "e1".into(),
        name: "Main".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}/", addr),
        public_host: String::new(),
        api_key: "secret-emby-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    let res = dispatcher.test_emby_server(&srv).await.unwrap();
    assert_eq!(seen_key.lock().as_str(), "secret-emby-key");
    assert_eq!(res.server_name, "LivingRoom-Emby");
    assert_eq!(res.version, "4.8.10.0");
    assert_eq!(res.operating_system, "Linux");
    assert_eq!(res.libraries.len(), 1);
    assert_eq!(res.libraries[0].name, "Anime");
    assert_eq!(res.libraries[0].item_id, "lib-anime");
    assert_eq!(
        res.libraries[0].locations,
        vec!["/media/anime", "/media/anime2"]
    );

    // Non-success HTTP status returns error
    fail_info.store(true, Ordering::SeqCst);
    let err = dispatcher.test_emby_server(&srv).await.unwrap_err();
    assert!(err.to_string().contains("401"));

    // Empty api_key is rejected before network call
    srv.api_key.clear();
    let empty_err = dispatcher.test_emby_server(&srv).await.unwrap_err();
    assert!(empty_err.to_string().contains("API Key"));

    handle.abort();
}

#[tokio::test]
async fn test_emby_notify_filtering_manual_fallback_and_poster_validation() {
    use axum::{
        extract::{Path as AxumPath, Query},
        http::{header, StatusCode},
        routing::{get, post},
        Json, Router,
    };

    let updated_payloads = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let poster_queries = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));

    let app =
        Router::new()
            .route(
                "/emby/Library/Media/Updated",
                post({
                    let up = updated_payloads.clone();
                    move |Json(body): Json<serde_json::Value>| async move {
                        up.lock().push(body);
                        StatusCode::NO_CONTENT
                    }
                }),
            )
            .route(
                "/emby/Items",
                get(|| async { Json(json!({ "Items": [] })) }),
            )
            .route(
                "/emby/Items/:item_id/Images/Primary",
                get({
                    let pq = poster_queries.clone();
                    move |AxumPath(_id): AxumPath<String>,
                          Query(q): Query<HashMap<String, String>>| async move {
                        pq.lock().push(q);
                        ([(header::CONTENT_TYPE, "image/jpeg")], b"img-ok".to_vec())
                    }
                }),
            );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-a".into(),
        name: "Emby-A".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}/", addr),
        public_host: "https://emby.example.com/".into(),
        api_key: "k-123".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: "/local/strm".into(),
            to_prefix: "/emby/media".into(),
        }],
    };

    // notify_emby_changes honors refresh_on_metadata=false, path_mappings, and UpdateType
    let events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/A/a.mkv".into(),
            local_path: "/local/strm/Movies/A/a.strm".into(),
            file_size: 10,
        },
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/B/b.mkv".into(),
            local_path: "/local/strm/Movies/B/b.strm".into(),
            file_size: 0,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/C/poster.jpg".into(),
            local_path: "/local/strm/Movies/C/poster.jpg".into(),
            file_size: 50,
        },
    ];
    let logs = dispatcher
        .notify_emby_changes(
            std::slice::from_ref(&srv),
            &events,
            &["/local/strm/Movies".into()],
        )
        .await;
    assert_eq!(logs.len(), 1);
    assert!(logs[0].contains("2 条变更"));
    {
        let recorded = updated_payloads.lock();
        assert_eq!(recorded.len(), 1);
        let updates = recorded[0]["Updates"].as_array().unwrap();
        assert_eq!(updates.len(), 2);
        assert!(updates
            .iter()
            .any(|u| u["Path"] == "/emby/media/Movies/A/a.strm" && u["UpdateType"] == "Created"));
        assert!(updates
            .iter()
            .any(|u| u["Path"] == "/emby/media/Movies/B/b.strm" && u["UpdateType"] == "Deleted"));
    }

    // manual_force_refresh_emby falls back to /emby/Library/Media/Updated when Items is empty
    let manual = dispatcher
        .manual_force_refresh_emby(
            std::slice::from_ref(&srv),
            Some("emby-a"),
            "/local/strm/Movies/A",
            true,
            true,
        )
        .await
        .unwrap();
    assert_eq!(manual.len(), 1);
    assert!(manual[0].contains("/Library/Media/Updated"));
    assert!(manual[0].contains("/emby/media/Movies/A"));

    // Non-matching server_id returns error
    assert!(dispatcher
        .manual_force_refresh_emby(
            std::slice::from_ref(&srv),
            Some("unknown-id"),
            "/local/strm/Movies/A",
            false,
            false
        )
        .await
        .is_err());

    // proxy_emby_poster rejects invalid item_id and sends maxWidth=340, quality=85, api_key
    for bad_id in ["", "../etc/passwd", "foo/bar", "id with space", "a?b=c"] {
        let err = dispatcher
            .proxy_emby_poster(&srv, bad_id)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("非法 Emby ItemId"),
            "expected invalid item_id error for {:?}, got {}",
            bad_id,
            err
        );
    }
    let (bytes, ct) = dispatcher
        .proxy_emby_poster(&srv, "item_42-ok")
        .await
        .unwrap();
    assert_eq!(bytes, b"img-ok");
    assert_eq!(ct, "image/jpeg");
    {
        let qs = poster_queries.lock();
        assert_eq!(qs.len(), 1);
        assert_eq!(qs[0].get("maxWidth").map(String::as_str), Some("340"));
        assert_eq!(qs[0].get("quality").map(String::as_str), Some("85"));
        assert_eq!(qs[0].get("api_key").map(String::as_str), Some("k-123"));
    }

    handle.abort();
}

#[tokio::test]
async fn test_emby_validation_malformed_json_and_jellyfin_path_and_auth() {
    use axum::{
        extract::Query,
        http::{HeaderMap, StatusCode},
        routing::get,
        Json, Router,
    };

    let jf_seen_header = Arc::new(Mutex::new(String::new()));
    let jf_had_api_key_query = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let app = Router::new()
        .route(
            "/emby/System/Info",
            get(|| async { (StatusCode::OK, "{not-valid-json") }),
        )
        .route(
            "/System/Info",
            get({
                let hdr = jf_seen_header.clone();
                let had_q = jf_had_api_key_query.clone();
                move |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    *hdr.lock() = headers
                        .get("x-emby-token")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    if q.contains_key("api_key") {
                        had_q.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    Json(json!({
                        "ServerName": "Jellyfin-Box",
                        "Version": "10.9.11",
                        "OperatingSystemDisplayName": "Linux"
                    }))
                }
            }),
        )
        .route(
            "/Library/VirtualFolders",
            get(|| async {
                Json(json!([{
                    "Name": "Movies",
                    "ItemId": "jf-lib-1",
                    "Locations": ["/jellyfin/movies"]
                }]))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _handle = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Empty/whitespace host must be rejected before network call
    let blank_host_srv = EmbyServerConfig {
        id: "e-blank".into(),
        name: "BlankHost".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "   ".into(),
        public_host: String::new(),
        api_key: "secret-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    assert!(dispatcher.test_emby_server(&blank_host_srv).await.is_err());

    // Malformed JSON from /emby/System/Info returns an error
    let malformed_srv = EmbyServerConfig {
        host: format!("http://{}", addr),
        ..blank_host_srv.clone()
    };
    assert!(dispatcher.test_emby_server(&malformed_srv).await.is_err());

    // Jellyfin uses root paths without /emby prefix and authenticates via X-Emby-Token only
    let jf_srv = EmbyServerConfig {
        id: "jf-1".into(),
        name: "JellyfinMain".into(),
        server_type: crate::models::MediaServerType::Jellyfin,
        host: format!("http://{}", addr),
        api_key: "jf-token-xyz".into(),
        ..blank_host_srv
    };
    let jf_res = dispatcher.test_emby_server(&jf_srv).await.unwrap();
    assert_eq!(jf_res.server_name, "Jellyfin-Box");
    assert_eq!(jf_res.version, "10.9.11");
    assert_eq!(jf_res.libraries.len(), 1);
    assert_eq!(jf_res.libraries[0].name, "Movies");
    assert_eq!(jf_seen_header.lock().as_str(), "jf-token-xyz");
    assert!(
        !jf_had_api_key_query.load(std::sync::atomic::Ordering::SeqCst),
        "Jellyfin requests must not send api_key in query string"
    );
}
