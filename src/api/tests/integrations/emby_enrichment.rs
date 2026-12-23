use super::super::*;
use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_emby_webhook_multipart_enriches_library_metadata_and_poster() {
    use axum::routing::get;
    use tower::ServiceExt;

    let captured_custom = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_cap = Arc::clone(&captured_custom);

    let mock_app = axum::Router::new()
        .route(
            "/emby/Library/SelectableMediaFolders",
            get(|| async {
                Json(json!([{
                    "Name": "新番连载",
                    "SubFolders": [{ "Path": "/mnt2/strm/pilipili/动漫" }]
                }]))
            }),
        )
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [{
                        "Id": "series-42",
                        "Overview": "系列总剧情简介",
                        "CommunityRating": 8.6,
                        "ProviderIds": { "Tmdb": "261343", "Imdb": "tt35769369" }
                    }]
                }))
            }),
        )
        .route(
            "/emby/Items/series-42/Images/Primary",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF, 0xD9],
                )
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(payload): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_cap);
                async move {
                    cap.lock().push(payload);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.emby_webhook.callback_secret = "mp-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-1".into(),
        name: "Genshin".into(),
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        enabled: true,
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let data_json = serde_json::to_string(&json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-99",
            "SeriesId": "series-42",
            "Type": "Episode",
            "Name": "第9话",
            "SeriesName": "弹珠汽水瓶里的千岁同学",
            "ParentIndexNumber": 1,
            "IndexNumber": 9,
            "Path": "/mnt2/strm/pilipili/动漫/千岁同学/Season 1/S01E09.strm"
        }
    }))
    .unwrap();
    let boundary = "----EmbyMultipartBoundary";
    let body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"data\"\r\nContent-Type: application/json\r\n\r\n{json}\r\n--{b}--\r\n",
        b = boundary,
        json = data_json
    );

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=mp-secret")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={}", boundary),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    {
        let payloads = captured_custom.lock();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["title"], "Emby 新媒体入库通知");
        let content = payloads[0]["content"].as_str().unwrap_or_default();
        assert!(content.contains("弹珠汽水瓶里的千岁同学 S01 E09"));
        assert!(content.contains("评分：8.6/10"));
        assert!(content.contains("媒体库：新番连载"));
        assert!(content.contains("TMDB ID：261343"));
        assert!(content.contains("IMDB ID：tt35769369"));
        assert!(content.contains("系列总剧情简介"));
    }

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_rejects_unmatched_http_url_without_calling_emby() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&emby_hits);

    let mock_emby = Router::new().fallback(move || {
        let hits = Arc::clone(&hits_clone);
        async move {
            hits.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-primary".into(),
        name: "Primary".into(),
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
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "https://unmatched.example.com/d/Movies/ep1.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let err_msg = body_json["error"].as_str().unwrap_or_default();
    assert!(
        err_msg.contains("unmatched.example.com"),
        "expected clear validation error mentioning unmatched URL, got: {}",
        err_msg
    );
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        0,
        "unmatched HTTP URL must make zero calls to Emby"
    );

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_rejects_empty_subtitles_only_mode() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "/strm/Movies/Demo.strm",
                        "refresh_mode": "subtitles_only",
                        "replace_all_metadata": false,
                        "replace_all_images": false,
                        "sync_external_subtitles": false,
                        "extract_missing_media_info": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(
        body_json["error"]
            .as_str()
            .unwrap_or_default()
            .contains("仅神医同步模式"),
        "expected validation error for empty subtitles_only, got: {}",
        body_json
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_force_refresh_partial_failure_returns_counts_and_warn_log() {
    use axum::routing::{get, post};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let ok_emby = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [{ "Id": "ep-ok" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let ok_handle = tokio::spawn(async move {
        let _ = axum::serve(ok_listener, ok_emby).await;
    });

    let bad_emby = Router::new().route(
        "/emby/Items",
        get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let bad_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let bad_handle = tokio::spawn(async move {
        let _ = axum::serve(bad_listener, bad_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-ok".into(),
        name: "Primary".into(),
        enabled: true,
        host: format!("http://{}", ok_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-bad".into(),
        name: "Secondary".into(),
        enabled: true,
        host: format!("http://{}", bad_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let mut log_rx = state.coord.log_tx.subscribe();
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "/strm/Movies/Demo.strm",
                        "replace_all_metadata": false,
                        "replace_all_images": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body_json["failed_count"], 1);
    assert_eq!(body_json["partial_failure"], true);
    let results = body_json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0].as_str().unwrap().contains("Emby [Primary]"));
    assert!(results[1]
        .as_str()
        .unwrap()
        .contains("Emby [Secondary] 刷新失败"));

    let mut emitted = Vec::new();
    while let Ok(entry) = log_rx.try_recv() {
        if entry.scope == "EmbyForceRefresh" {
            emitted.push((entry.level, entry.message));
        }
    }
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "SUCCESS" && msg.contains("Emby [Primary]")),
        "expected SUCCESS log for Primary, got: {:?}",
        emitted
    );
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "WARN" && msg.contains("Emby [Secondary] 刷新失败")),
        "expected WARN log for Secondary, got: {:?}",
        emitted
    );

    state.coord.shutdown_log_writer().await;
    ok_handle.abort();
    bad_handle.abort();
}

#[tokio::test]
async fn test_emby_debounced_season_drop_defers_enrichment_and_runs_single_pass_on_flush() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_items_hits = Arc::new(AtomicUsize::new(0));
    let emby_folders_hits = Arc::new(AtomicUsize::new(0));
    let mp_hits = Arc::new(AtomicUsize::new(0));
    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let (delivered_tx, mut delivered_rx) = tokio::sync::watch::channel(false);

    let items_srv = Arc::clone(&emby_items_hits);
    let folders_srv = Arc::clone(&emby_folders_hits);
    let mp_srv = Arc::clone(&mp_hits);
    let custom_srv = Arc::clone(&captured_custom);
    let done_tx = delivered_tx.clone();

    let mock_router = axum::Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&items_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [
                            {
                                "Id": "series-season-drop",
                                "Type": "Series",
                                "Name": "Frieren",
                                "Overview": "Enriched series overview",
                                "CommunityRating": 9.2,
                                "ProductionYear": 2023,
                                "ProviderIds": { "Tmdb": "209867" }
                            }
                        ]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&folders_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([
                        {
                            "Name": "AnimeLibrary",
                            "SubFolders": [{ "Path": "/media/anime" }]
                        }
                    ]))
                }
            }),
        )
        .route(
            "/api/v1/media/recognize",
            axum::routing::get(move || {
                let hits = Arc::clone(&mp_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "meta_info": { "resource_pix": "1080p" },
                        "media_info": { "tmdb_id": 209867 }
                    }))
                }
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_srv);
                let tx = done_tx.clone();
                async move {
                    cap.lock().push(body);
                    let _ = tx.send(true);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "debounce-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.enabled = true;
    cfg.telegram.notify_emby_event = true;
    cfg.telegram.emby_aggregate_window_secs = 1;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-debounce".into(),
        name: "MockEmby".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "emby-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = format!("http://{}", addr);
    cfg.moviepilot.enable_recognize_fallback = true;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MockNotify".into();
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    for (ep, path, provider_ids) in [
        (1u32, "/media/anime/Frieren/Season 1/S01E01.strm", json!({})),
        (
            2u32,
            "/media/anime/Frieren/Season 1/S01E02.strm",
            json!({ "Imdb": "tt22248376" }),
        ),
        (3u32, "/media/anime/Frieren/Season 1/S01E03.strm", json!({})),
    ] {
        let status = send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=debounce-secret",
            json!({
                "Event": "library.new",
                "Item": {
                    "Id": format!("ep-{}", ep),
                    "SeriesId": "series-season-drop",
                    "Type": "Episode",
                    "Name": format!("Episode {}", ep),
                    "SeriesName": "Frieren",
                    "ParentIndexNumber": 1,
                    "IndexNumber": ep,
                    "Path": path,
                    "ProviderIds": provider_ids
                }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby item enrichment"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby library lookup"
    );
    assert_eq!(
        mp_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline MoviePilot calls"
    );

    tokio::time::timeout(Duration::from_secs(5), delivered_rx.wait_for(|&done| done))
        .await
        .expect("debounced season batch should flush and deliver notification")
        .unwrap();

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby item enrichment once"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby library lookup once"
    );
    assert!(
        mp_hits.load(Ordering::SeqCst) <= 1,
        "flushed season batch must run MoviePilot recognize at most once"
    );

    let payloads = captured_custom.lock().clone();
    assert_eq!(payloads.len(), 1);
    let content = payloads[0]["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("S01 E01-E03"),
        "expected merged episode range S01 E01-E03, got: {}",
        content
    );
    assert!(
        content.contains("9.2/10"),
        "expected enriched rating, got: {}",
        content
    );
    assert!(
        content.contains("AnimeLibrary"),
        "expected enriched library name, got: {}",
        content
    );
    assert!(
        content.contains("Enriched series overview"),
        "expected enriched overview, got: {}",
        content
    );
    assert!(
        content.contains("tt22248376"),
        "expected episode 2 fallback imdb_id to be preserved via merge_emby_cards, got: {}",
        content
    );

    assert!(
        state
            .coord
            .dispatcher
            .shutdown_drain(Duration::from_secs(2))
            .await
    );
    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}
