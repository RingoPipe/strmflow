use super::super::*;
use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::http::StatusCode;
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_library_new_multi_server_routing_and_unknown_server_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().expect("tempdir");

    let primary_items_hits = Arc::new(AtomicUsize::new(0));
    let primary_folders_hits = Arc::new(AtomicUsize::new(0));
    let primary_ancestors_hits = Arc::new(AtomicUsize::new(0));
    let primary_images_hits = Arc::new(AtomicUsize::new(0));

    let p_items = Arc::clone(&primary_items_hits);
    let p_folders = Arc::clone(&primary_folders_hits);
    let p_ancestors = Arc::clone(&primary_ancestors_hits);
    let p_images = Arc::clone(&primary_images_hits);

    let primary_router = Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_items);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "item-1",
                            "Type": "Movie",
                            "Name": "PrimaryWrongMovie",
                            "Overview": "Primary overview should not be used",
                            "CommunityRating": 5.0
                        }]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_folders);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Name": "PrimaryLibrary", "SubFolders": [{ "Path": "/media/primary" }] }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Ancestors",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_ancestors);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Type": "CollectionFolder", "Name": "PrimaryAncestorLib" }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Images/Backdrop/0",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_images);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/jpeg")],
                        b"PRIMARY_COVER".to_vec(),
                    )
                }
            }),
        );

    let secondary_items_hits = Arc::new(AtomicUsize::new(0));
    let secondary_folders_hits = Arc::new(AtomicUsize::new(0));
    let secondary_ancestors_hits = Arc::new(AtomicUsize::new(0));
    let secondary_images_hits = Arc::new(AtomicUsize::new(0));

    let s_items = Arc::clone(&secondary_items_hits);
    let s_folders = Arc::clone(&secondary_folders_hits);
    let s_ancestors = Arc::clone(&secondary_ancestors_hits);
    let s_images = Arc::clone(&secondary_images_hits);

    let secondary_router = Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_items);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "sec-movie-1",
                            "Type": "Movie",
                            "Name": "SecondaryFilm",
                            "Overview": "Secondary enriched overview",
                            "CommunityRating": 8.9,
                            "ProductionYear": 2025
                        }]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_folders);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Ancestors",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_ancestors);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Type": "CollectionFolder", "Name": "SecondaryCinema" }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Images/Backdrop/0",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_images);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/jpeg")],
                        b"SECONDARY_COVER".to_vec(),
                    )
                }
            }),
        );

    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_srv = Arc::clone(&captured_custom);
    let notify_router = Router::new().route(
        "/notify",
        axum::routing::post(move |Json(body): Json<serde_json::Value>| {
            let cap = Arc::clone(&custom_srv);
            async move {
                cap.lock().push(body);
                StatusCode::OK
            }
        }),
    );

    let primary_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let primary_addr = primary_listener.local_addr().unwrap();
    let primary_handle = tokio::spawn(async move {
        let _ = axum::serve(primary_listener, primary_router).await;
    });

    let secondary_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let secondary_addr = secondary_listener.local_addr().unwrap();
    let secondary_handle = tokio::spawn(async move {
        let _ = axum::serve(secondary_listener, secondary_router).await;
    });

    let notify_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let notify_addr = notify_listener.local_addr().unwrap();
    let notify_handle = tokio::spawn(async move {
        let _ = axum::serve(notify_listener, notify_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_webhook.callback_secret = "multi-new-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.emby_aggregate_window_secs = 0;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-1".into(),
            name: "PrimaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: format!("http://{}", primary_addr),
            public_host: "https://primary.emby.test".into(),
            api_key: "primary-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: "/strm/primary/".into(),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-2".into(),
            name: "SecondaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: format!("http://{}", secondary_addr),
            public_host: "https://secondary.emby.test".into(),
            api_key: "secondary-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: "/strm/secondary/".into(),
                to_prefix: "/media/secondary/".into(),
            }],
        },
    ];
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MultiNotify".into();
    cfg.custom_notify.url = format!("http://{}/notify", notify_addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    // Explicit query server_id routes /emby/Items, library lookup, ancestors, cover proxy, and public_host to secondary.
    let status_qid = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret&server_id=emby-2",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "sec-movie-1",
                "Type": "Movie",
                "Name": "SecondaryFilm",
                "Path": "/unmapped/SecondaryFilm.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_qid, StatusCode::OK);

    // Payload Server.Name without server_id routes enrichment to secondary.
    let status_name = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret",
        json!({
            "Event": "library.new",
            "Server": { "Id": "remote-emby-uuid", "Name": "SecondaryEmby" },
            "Item": {
                "Id": "sec-movie-2",
                "Type": "Movie",
                "Name": "SecondaryByName",
                "Path": "/unmapped/SecondaryByName.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_name, StatusCode::OK);

    // Longest-prefix path_mappings fallback without server_id or payload server metadata routes to secondary.
    let status_path = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "sec-movie-3",
                "Type": "Movie",
                "Name": "SecondaryByPath",
                "Path": "/media/secondary/Movies/SecondaryByPath.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_path, StatusCode::OK);

    // Explicit unknown server_id must never query the primary Emby server or emit primary public_host.
    let status_unknown = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret&server_id=unknown-node",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "foreign-item-99",
                "Type": "Movie",
                "Name": "ForeignFilm",
                "Path": "/media/primary/ForeignFilm.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_unknown, StatusCode::OK);

    assert_eq!(
        primary_items_hits.load(Ordering::SeqCst),
        0,
        "primary Emby /emby/Items must never be queried for secondary or unknown server_id requests"
    );
    assert_eq!(
        primary_folders_hits.load(Ordering::SeqCst),
        0,
        "primary Emby library folders must never be queried"
    );
    assert_eq!(
        primary_ancestors_hits.load(Ordering::SeqCst),
        0,
        "primary Emby ancestors must never be queried"
    );
    assert_eq!(
        primary_images_hits.load(Ordering::SeqCst),
        0,
        "primary Emby cover images must never be queried"
    );

    assert_eq!(secondary_items_hits.load(Ordering::SeqCst), 3);
    assert!(secondary_folders_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(secondary_ancestors_hits.load(Ordering::SeqCst), 3);
    assert_eq!(secondary_images_hits.load(Ordering::SeqCst), 3);

    let payloads = captured_custom.lock().clone();
    assert_eq!(payloads.len(), 4);
    for (idx, payload) in payloads.iter().take(3).enumerate() {
        let content = payload["content"].as_str().unwrap_or_default();
        assert!(
            content.contains("https://secondary.emby.test"),
            "notification {} must contain secondary public_host, got: {}",
            idx,
            content
        );
        assert!(
            content.contains("SecondaryCinema"),
            "notification {} must contain secondary library name, got: {}",
            idx,
            content
        );
        assert!(
            content.contains("Secondary enriched overview"),
            "notification {} must contain secondary overview, got: {}",
            idx,
            content
        );
    }

    let unknown_content = payloads[3]["content"].as_str().unwrap_or_default();
    assert!(
        !unknown_content.contains("https://primary.emby.test"),
        "unknown server_id notification must not emit primary public_host, got: {}",
        unknown_content
    );
    assert!(
        !unknown_content.contains("Primary overview"),
        "unknown server_id notification must not include primary metadata, got: {}",
        unknown_content
    );

    state.coord.shutdown_log_writer().await;
    primary_handle.abort();
    secondary_handle.abort();
    notify_handle.abort();
}

#[tokio::test]
async fn test_emby_library_deleted_ignores_unknown_disabled_and_mismatched_explicit_server_id() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root_primary = tmp.path().join("strm_primary");
    let strm_root_secondary = tmp.path().join("strm_secondary");
    std::fs::create_dir_all(strm_root_primary.join("Anime")).unwrap();
    std::fs::create_dir_all(strm_root_secondary.join("Movies")).unwrap();

    let primary_mapped_strm = strm_root_primary.join("Anime").join("mapped.strm");
    let primary_direct_strm = strm_root_primary.join("Anime").join("direct.strm");
    std::fs::write(&primary_mapped_strm, "/mnt/primary/Anime/mapped.mkv").unwrap();
    std::fs::write(&primary_direct_strm, "/mnt/primary/Anime/direct.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "delete-guard-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-primary".into(),
            name: "PrimaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-secondary".into(),
            name: "SecondaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8097".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_secondary.to_string_lossy()),
                to_prefix: "/media/secondary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-disabled".into(),
            name: "DisabledEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: false,
            host: "http://127.0.0.1:8098".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
    ];

    let state = build_test_api_state(tmp.path(), &cfg);
    let task_primary = sample_sync_task("t_pri_guard", &strm_root_primary.to_string_lossy());
    let task_secondary = sample_sync_task("t_sec_guard", &strm_root_secondary.to_string_lossy());
    state.coord.db.upsert_task(&task_primary).await.unwrap();
    state.coord.db.upsert_task(&task_secondary).await.unwrap();

    let direct_path_str = primary_direct_strm.to_string_lossy().replace('\\', "/");

    for (server_id, item_path, label) in [
        (
            "unknown-node",
            "/media/primary/Anime/mapped.strm",
            "unknown server_id with mapped path",
        ),
        (
            "unknown-node",
            direct_path_str.as_str(),
            "unknown server_id with direct STRM-root path",
        ),
        (
            "emby-disabled",
            "/media/primary/Anime/mapped.strm",
            "disabled server_id with mapped path",
        ),
        (
            "emby-disabled",
            direct_path_str.as_str(),
            "disabled server_id with direct STRM-root path",
        ),
        (
            "emby-secondary",
            "/media/primary/Anime/mapped.strm",
            "explicit enabled secondary server_id with primary-only mapped path",
        ),
    ] {
        let uri = format!(
            "/api/webhook/emby?token=delete-guard-secret&server_id={}",
            server_id
        );
        let status = send_emby_webhook_request(
            state.clone(),
            &uri,
            json!({
                "Event": "library.deleted",
                "Item": { "Name": "GuardedItem", "Path": item_path }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "failed case: {}", label);
        assert!(
            primary_mapped_strm.exists(),
            "primary mapped .strm must not be deleted for {}",
            label
        );
        assert!(
            primary_direct_strm.exists(),
            "primary direct .strm must not be deleted for {}",
            label
        );
    }

    let warn_logs: Vec<String> = state
        .coord
        .log_ring
        .lock()
        .iter()
        .filter(|l| l.level == "WARN" && l.scope == "EmbyDeleteSync")
        .map(|l| l.message.clone())
        .collect();
    assert!(
        warn_logs.iter().any(|m| m.contains("unknown-node")),
        "expected EmbyDeleteSync WARN log for unknown-node, got: {:?}",
        warn_logs
    );
    assert!(
        warn_logs.iter().any(|m| m.contains("emby-disabled")),
        "expected EmbyDeleteSync WARN log for emby-disabled, got: {:?}",
        warn_logs
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_jellyfin_inbound_webhook_boundaries_and_normalization() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_notified = Arc::new(tokio::sync::Notify::new());
    let custom_srv = Arc::clone(&captured_custom);
    let notify_sig = Arc::clone(&custom_notified);
    let notify_router = Router::new().route(
        "/notify",
        axum::routing::post(move |Json(body): Json<serde_json::Value>| {
            let cap = Arc::clone(&custom_srv);
            let sig = Arc::clone(&notify_sig);
            async move {
                cap.lock().push(body);
                sig.notify_one();
                StatusCode::OK
            }
        }),
    );
    let notify_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let notify_addr = notify_listener.local_addr().unwrap();
    let notify_handle = tokio::spawn(async move {
        let _ = axum::serve(notify_listener, notify_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.server.block_private_outbound = false;
    cfg.emby_webhook.callback_secret = "jf-webhook-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.emby_aggregate_window_secs = 0;
    cfg.emby_servers = vec![EmbyServerConfig {
        id: "jf-1".into(),
        name: "LocalJellyfin".into(),
        server_type: crate::models::MediaServerType::Jellyfin,
        enabled: true,
        host: "http://127.0.0.1:1".into(),
        public_host: "https://jf.example.test".into(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }];
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "JF Capture".into();
    cfg.custom_notify.url = format!("http://{}/notify", notify_addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    // Missing or invalid token must be rejected with 403 Forbidden.
    for uri in [
        "/api/webhook/jellyfin",
        "/api/webhook/jellyfin?token=wrong-secret",
    ] {
        let (status, _, _) = call_router(
            state.clone(),
            build_json_request("POST", uri, None, r#"{"NotificationType":"ItemAdded"}"#),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "uri={uri}");
    }

    // Malformed JSON body must return 400 Bad Request.
    let (bad_json_status, _, _) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/webhook/jellyfin?token=jf-webhook-secret",
            None,
            "{not-valid-json",
        ),
    )
    .await;
    assert_eq!(bad_json_status, StatusCode::BAD_REQUEST);

    // Multipart payload without a data/payload part must return 400 Bad Request.
    let boundary = "----StrmFlowTestBoundary";
    let multipart_body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\nhello\r\n--{boundary}--\r\n"
    );
    let (bad_mp_status, _, _) = call_router(
        state.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/webhook/jellyfin?token=jf-webhook-secret")
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(multipart_body))
            .unwrap(),
    )
    .await;
    assert_eq!(bad_mp_status, StatusCode::BAD_REQUEST);

    // Valid Jellyfin ItemAdded payload must normalize and return 200 OK.
    let (ok_status, _, _) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/webhook/jellyfin?token=jf-webhook-secret&server_id=jf-1",
            None,
            json!({
                "NotificationType": "ItemAdded",
                "ItemId": "jf-item-1",
                "ItemType": "Movie",
                "Name": "Jellyfin Arrival",
                "Year": "2026",
                "ServerName": "LocalJellyfin"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(ok_status, StatusCode::OK);

    if captured_custom.lock().is_empty() {
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            custom_notified.notified(),
        )
        .await
        .expect("expected Jellyfin ItemAdded webhook to dispatch custom notify");
    }
    let received = captured_custom.lock().clone();
    assert!(
        !received.is_empty(),
        "expected Jellyfin ItemAdded webhook to dispatch custom notify"
    );
    let dispatched_text = format!(
        "{}\n{}",
        received[0]["title"].as_str().unwrap_or_default(),
        received[0]["content"].as_str().unwrap_or_default()
    );
    assert!(
        dispatched_text.contains("Jellyfin Arrival"),
        "expected normalized Jellyfin title in dispatched payload, got: {}",
        received[0]
    );
    assert!(
        dispatched_text.contains("2026"),
        "expected normalized Jellyfin year in dispatched payload, got: {}",
        received[0]
    );

    notify_handle.abort();
    state.coord.shutdown_log_writer().await;
}
