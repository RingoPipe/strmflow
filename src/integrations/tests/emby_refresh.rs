use super::super::*;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_notify_emby_changes_dispatches_servers_concurrently() {
    use axum::{routing::post, Router};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let hits = Arc::new(AtomicUsize::new(0));
    let mut servers = Vec::new();
    let mut handles = Vec::new();

    // Spawn 3 mock Emby servers, each configured with time_delay = 1s.
    // Sequential dispatch would take >= 3.0s; concurrent dispatch should finish in ~1.0s.
    for i in 0..3 {
        let hits_c = hits.clone();
        let app = Router::new().route(
            "/emby/Library/Media/Updated",
            post(move || {
                let h = hits_c.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    axum::http::StatusCode::NO_CONTENT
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
            id: format!("emby_{}", i),
            name: format!("Emby-{}", i),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "test-key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            time_delay: 1,
            path_mappings: vec![],
        });
    }

    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Drive/Movies/Test (2026)/Test.mkv".into(),
        local_path: "/strm/Movies/Test (2026)/Test.strm".into(),
        file_size: 1024,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let t0 = std::time::Instant::now();
    let logs = dispatcher
        .notify_emby_changes(&servers, &events, &["/strm/Movies".into()])
        .await;
    let elapsed = t0.elapsed();

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert_eq!(logs.len(), 3);
    assert!(
        elapsed < Duration::from_millis(2400),
        "3 Emby servers with 1s delay each should run concurrently (<2.4s), took {:?}",
        elapsed
    );
}

#[tokio::test]
async fn test_notify_emby_changes_and_manual_force_refresh_concurrent() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let item_refresh_hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let mut servers = Vec::new();
    let mut handles = Vec::new();

    for idx in 0..2 {
        let hits_c = item_refresh_hits.clone();
        let cur_c = in_flight.clone();
        let max_c = max_in_flight.clone();

        let app = Router::new()
            .route(
                "/emby/Library/Media/Updated",
                post(|| async { StatusCode::NO_CONTENT }),
            )
            .route(
                "/emby/Items",
                get(|| async {
                    Json(json!({
                        "Items": [
                            { "Id": "item-1" },
                            { "Id": "item-2" },
                            { "Id": "item-3" },
                            { "Id": "item-4" }
                        ]
                    }))
                }),
            )
            .route(
                "/emby/Items/:id/Refresh",
                post(move |AxumPath(_id): AxumPath<String>| {
                    let h = hits_c.clone();
                    let cur = cur_c.clone();
                    let mx = max_c.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(80)).await;
                        cur.fetch_sub(1, Ordering::SeqCst);
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::NO_CONTENT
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
            id: format!("srv-{}", idx + 1),
            name: format!("Emby-{}", idx + 1),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            time_delay: 1,
            path_mappings: vec![],
        });
    }

    let events = vec![DownstreamChangeEvent {
        action: "wash_upgrade".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/Demo (2026)/Demo.mkv".into(),
        local_path: "/strm/Movies/Demo (2026)/Demo.strm".into(),
        file_size: 2048,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = tokio::time::timeout(
        Duration::from_secs(5),
        dispatcher.notify_emby_changes(&servers, &events, &["/strm/Movies".into()]),
    )
    .await
    .expect("notify_emby_changes timed out");

    let notify_peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        notify_peak >= 2,
        "2 servers x 4 refresh items must overlap concurrently, peak={}",
        notify_peak
    );
    assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
    assert_eq!(logs.len(), 4);
    assert!(logs[0].contains("Emby-1"));
    assert!(logs[1].contains("ItemId=[item-1,item-2,item-3,item-4]"));
    assert!(logs[2].contains("Emby-2"));
    assert!(logs[3].contains("ItemId=[item-1,item-2,item-3,item-4]"));

    // Verify manual_force_refresh_emby also runs servers & per-item refreshes concurrently
    item_refresh_hits.store(0, Ordering::SeqCst);
    max_in_flight.store(0, Ordering::SeqCst);
    let manual_logs = tokio::time::timeout(
        Duration::from_secs(5),
        dispatcher.manual_force_refresh_emby(
            &servers,
            None,
            "/strm/Movies/Demo (2026)/Demo.strm",
            false,
            true,
        ),
    )
    .await
    .expect("manual_force_refresh_emby timed out")
    .unwrap();

    for h in handles {
        h.abort();
    }

    let manual_peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        manual_peak >= 2,
        "manual_force_refresh_emby across 2 servers x 4 items must overlap concurrently, peak={}",
        manual_peak
    );
    assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
    assert_eq!(manual_logs.len(), 2);
    assert!(manual_logs[0].contains("Emby-1"));
    assert!(manual_logs[1].contains("Emby-2"));
}

#[tokio::test]
async fn test_strm_assistant_external_subtitle_sync_manual_and_auto() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };
    use std::collections::HashMap;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let season_dir = tmp_dir.path().join("Show (2026)").join("Season 1");
    std::fs::create_dir_all(&season_dir).unwrap();
    let ep1_strm = season_dir.join("Show - S01E01.strm");
    let ep1_sub = season_dir.join("Show - S01E01.zh.srt");
    let ep2_strm = season_dir.join("Show - S01E02.strm");
    std::fs::write(&ep1_strm, "https://example.invalid/ep1.mkv").unwrap();
    std::fs::write(&ep1_sub, "1\n00:00:01,000 --> 00:00:02,000\nhello\n").unwrap();
    std::fs::write(&ep2_strm, "https://example.invalid/ep2.mkv").unwrap();

    let ep1_path = ep1_strm.to_string_lossy().replace('\\', "/");
    let ep2_path = ep2_strm.to_string_lossy().replace('\\', "/");
    let ep1_sub_path = ep1_sub.to_string_lossy().replace('\\', "/");
    let season_path = season_dir.to_string_lossy().replace('\\', "/");

    let sync_calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let native_refresh_hits = Arc::new(AtomicUsize::new(0));
    let media_updated_hits = Arc::new(AtomicUsize::new(0));

    let ep1_p = ep1_path.clone();
    let ep2_p = ep2_path.clone();
    let season_p = season_path.clone();
    let sc = sync_calls.clone();
    let nrh = native_refresh_hits.clone();
    let muh = media_updated_hits.clone();

    let app = Router::new()
        .route(
            "/emby/Items",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let ep1_p = ep1_p.clone();
                let ep2_p = ep2_p.clone();
                let season_p = season_p.clone();
                async move {
                    if let Some(parent_id) = q.get("ParentId") {
                        if parent_id == "season-1" {
                            return Json(json!({
                                "Items": [
                                    {
                                        "Id": "ep-1",
                                        "Type": "Episode",
                                        "Path": ep1_p,
                                        "MediaSources": [{
                                            "MediaStreams": [
                                                { "Type": "Video" },
                                                { "Type": "Audio" }
                                            ]
                                        }]
                                    },
                                    {
                                        "Id": "ep-2",
                                        "Type": "Episode",
                                        "Path": ep2_p,
                                        "MediaSources": [{
                                            "MediaStreams": []
                                        }]
                                    }
                                ]
                            }));
                        }
                    }
                    let req_path = q.get("Path").cloned().unwrap_or_default();
                    if req_path == season_p {
                        Json(json!({
                            "Items": [{
                                "Id": "season-1",
                                "Type": "Season",
                                "Path": season_p
                            }]
                        }))
                    } else if req_path == ep1_p {
                        Json(json!({
                            "Items": [{
                                "Id": "ep-1",
                                "Type": "Episode",
                                "Path": ep1_p,
                                "MediaSources": [{
                                    "MediaStreams": [
                                        { "Type": "Video" },
                                        { "Type": "Audio" }
                                    ]
                                }]
                            }]
                        }))
                    } else {
                        Json(json!({ "Items": [] }))
                    }
                }
            }),
        )
        .route(
            "/emby/Items/SyncMediaInfo",
            post(
                move |Query(q): Query<HashMap<String, String>>,
                      Json(body): Json<serde_json::Value>| {
                    let sc = sc.clone();
                    async move {
                        let id = q.get("Id").cloned().unwrap_or_default();
                        let is_empty = body.as_array().map(|a| a.is_empty()).unwrap_or(false);
                        sc.lock().unwrap().push((
                            id.clone(),
                            if is_empty {
                                "read".into()
                            } else {
                                "write".into()
                            },
                        ));
                        if is_empty {
                            if id == "ep-1" {
                                Json(json!([{
                                    "MediaSourceInfo": {
                                        "MediaStreams": [
                                            { "Type": "Video" },
                                            { "Type": "Audio" }
                                        ]
                                    }
                                }]))
                            } else {
                                Json(json!([]))
                            }
                        } else {
                            Json(body)
                        }
                    }
                },
            ),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(move || {
                let nrh = nrh.clone();
                async move {
                    nrh.fetch_add(1, Ordering::SeqCst);
                    axum::http::StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/emby/Library/Media/Updated",
            post(move || {
                let muh = muh.clone();
                async move {
                    muh.fetch_add(1, Ordering::SeqCst);
                    axum::http::StatusCode::NO_CONTENT
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let srv = EmbyServerConfig {
        id: "emby-sa".into(),
        name: "Genshin".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: true,
        time_delay: 0,
        path_mappings: vec![],
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Directory manual refresh with only sync_external_subtitles skips native refresh and ffprobe
    let logs = dispatcher
        .manual_force_refresh_emby_with_options(
            std::slice::from_ref(&srv),
            Some("emby-sa"),
            &season_path,
            EmbyManualRefreshOptions {
                refresh_mode: None,
                replace_all_metadata: false,
                replace_all_images: false,
                sync_external_subtitles: true,
                extract_missing_media_info: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(native_refresh_hits.load(Ordering::SeqCst), 0);
    assert!(logs[0].contains("外挂字幕更新 1 条"), "got: {:?}", logs);
    assert!(logs[0].contains("跳过尚无媒体信息 1 条"), "got: {:?}", logs);
    {
        let calls = sync_calls.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                ("ep-1".to_string(), "read".to_string()),
                ("ep-1".to_string(), "write".to_string()),
            ]
        );
    }

    // Enabling extract_missing_media_info triggers single-item empty SyncMediaInfo only for ep-2
    sync_calls.lock().unwrap().clear();
    let logs_extract = dispatcher
        .manual_force_refresh_emby_with_options(
            std::slice::from_ref(&srv),
            Some("emby-sa"),
            &season_path,
            EmbyManualRefreshOptions {
                refresh_mode: None,
                replace_all_metadata: false,
                replace_all_images: false,
                sync_external_subtitles: true,
                extract_missing_media_info: true,
            },
        )
        .await
        .unwrap();
    assert!(
        logs_extract[0].contains("补提缺失媒体信息 1 条"),
        "got: {:?}",
        logs_extract
    );
    {
        let calls = sync_calls.lock().unwrap();
        let ep1_calls: Vec<&str> = calls
            .iter()
            .filter(|(id, _)| id == "ep-1")
            .map(|(_, op)| op.as_str())
            .collect();
        let ep2_calls: Vec<&str> = calls
            .iter()
            .filter(|(id, _)| id == "ep-2")
            .map(|(_, op)| op.as_str())
            .collect();
        assert_eq!(ep1_calls, vec!["read", "write"]);
        assert_eq!(ep2_calls, vec!["read"]);
    }

    // Auto notify_emby_changes pairs synced external subtitle with same-directory strm
    sync_calls.lock().unwrap().clear();
    let sub_event = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "metadata".into(),
        is_dir: false,
        cloud_rel_path: "/Drive/Show (2026)/Season 1/Show - S01E01.zh.srt".into(),
        local_path: ep1_sub_path,
        file_size: 64,
    }];
    let auto_logs = dispatcher
        .notify_emby_changes(std::slice::from_ref(&srv), &sub_event, &[])
        .await;
    assert_eq!(media_updated_hits.load(Ordering::SeqCst), 1);
    assert!(
        auto_logs.iter().any(|l| l.contains("神医外挂字幕")),
        "got: {:?}",
        auto_logs
    );
    {
        let calls = sync_calls.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                ("ep-1".to_string(), "read".to_string()),
                ("ep-1".to_string(), "write".to_string()),
            ]
        );
    }

    handle.abort();
}

#[tokio::test]
async fn test_manual_force_refresh_reverse_maps_emby_container_subtitle_path() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };
    use std::collections::HashMap;
    use std::sync::Mutex;

    let tmp = tempfile::TempDir::new().unwrap();
    let local_root = tmp.path().join("local_strm");
    let season_dir = local_root.join("Show (2026)").join("Season 1");
    std::fs::create_dir_all(&season_dir).unwrap();
    std::fs::write(
        season_dir.join("Show - S01E01.strm"),
        "http://example.com/ep1.mkv",
    )
    .unwrap();
    std::fs::write(
        season_dir.join("Show - S01E01.zh.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nhi\n",
    )
    .unwrap();

    let local_prefix = local_root.to_string_lossy().replace('\\', "/");
    let emby_prefix = "/emby/media";
    let emby_strm_path = format!("{}/Show (2026)/Season 1/Show - S01E01.strm", emby_prefix);
    let emby_sub_path = format!("{}/Show (2026)/Season 1/Show - S01E01.zh.srt", emby_prefix);

    let queried_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sync_calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let qp_clone = queried_paths.clone();
    let sc_clone = sync_calls.clone();
    let expected_strm = emby_strm_path.clone();

    let app = Router::new()
        .route(
            "/emby/Items",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let qp = qp_clone.clone();
                let exp = expected_strm.clone();
                async move {
                    if let Some(p) = q.get("Path") {
                        qp.lock().unwrap().push(p.clone());
                        if p == &exp {
                            return Json(json!({
                                "Items": [{
                                    "Id": "ep-container-1",
                                    "Type": "Episode",
                                    "Path": exp,
                                    "MediaSources": [{
                                        "MediaStreams": [
                                            { "Type": "Video", "IsExternal": false },
                                            { "Type": "Audio", "IsExternal": false }
                                        ]
                                    }]
                                }]
                            }));
                        }
                    }
                    Json(json!({ "Items": [] }))
                }
            }),
        )
        .route(
            "/emby/Items/SyncMediaInfo",
            post(
                move |Query(q): Query<HashMap<String, String>>,
                      Json(body): Json<serde_json::Value>| {
                    let sc = sc_clone.clone();
                    async move {
                        let id = q.get("Id").cloned().unwrap_or_default();
                        let is_empty = body.as_array().is_some_and(|a| a.is_empty());
                        sc.lock()
                            .unwrap()
                            .push((id, if is_empty { "read" } else { "write" }.to_string()));
                        if is_empty {
                            Json(json!([{ "MediaInfo": { "Streams": [] } }]))
                        } else {
                            Json(body)
                        }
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
        id: "emby-container".into(),
        name: "ContainerEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: true,
        time_delay: 0,
        path_mappings: vec![PathRule {
            from_prefix: local_prefix,
            to_prefix: emby_prefix.to_string(),
        }],
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = dispatcher
        .manual_force_refresh_emby_with_options(
            std::slice::from_ref(&srv),
            Some("emby-container"),
            &emby_sub_path,
            EmbyManualRefreshOptions {
                refresh_mode: None,
                replace_all_metadata: false,
                replace_all_images: false,
                sync_external_subtitles: true,
                extract_missing_media_info: false,
            },
        )
        .await
        .unwrap();

    assert!(logs[0].contains("外挂字幕更新 1 条"), "got: {:?}", logs);
    assert!(
        queried_paths.lock().unwrap().contains(&emby_strm_path),
        "expected Emby query for paired strm {}, got {:?}",
        emby_strm_path,
        *queried_paths.lock().unwrap()
    );
    assert_eq!(
        *sync_calls.lock().unwrap(),
        vec![
            ("ep-container-1".to_string(), "read".to_string()),
            ("ep-container-1".to_string(), "write".to_string()),
        ]
    );

    handle.abort();
}

#[tokio::test]
async fn test_manual_force_refresh_preserves_partial_logs_and_errors_when_all_fail() {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    let ok_app = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [{ "Id": "ok-item" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let ok_handle = tokio::spawn(async move {
        let _ = axum::serve(ok_listener, ok_app).await;
    });

    let fail_app = Router::new().route(
        "/emby/Items",
        get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fail_addr = fail_listener.local_addr().unwrap();
    let fail_handle = tokio::spawn(async move {
        let _ = axum::serve(fail_listener, fail_app).await;
    });

    let ok_srv = EmbyServerConfig {
        id: "srv-ok".into(),
        name: "EmbyOK".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", ok_addr),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    };
    let fail_srv = EmbyServerConfig {
        id: "srv-fail".into(),
        name: "EmbyFail".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", fail_addr),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    };
    let opts = EmbyManualRefreshOptions {
        refresh_mode: None,
        replace_all_metadata: false,
        replace_all_images: true,
        sync_external_subtitles: false,
        extract_missing_media_info: false,
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mixed = vec![ok_srv, fail_srv.clone()];
    let report = dispatcher
        .manual_force_refresh_emby_report(&mixed, None, "/strm/Movies/Demo.strm", opts)
        .await
        .expect("partial success must preserve succeeded server log");
    assert_eq!(report.entries.len(), 2);
    assert_eq!(report.failed_count, 1);
    assert!(!report.entries[0].failed);
    assert!(report.entries[0].message.contains("Emby [EmbyOK]"));
    assert!(report.entries[1].failed);
    assert!(report.entries[1]
        .message
        .contains("Emby [EmbyFail] 刷新失败"));

    let all_fail = vec![fail_srv];
    let err = dispatcher
        .manual_force_refresh_emby_with_options(&all_fail, None, "/strm/Movies/Demo.strm", opts)
        .await
        .expect_err("all-server failure must return Err");
    assert!(
        err.to_string().contains("Emby [EmbyFail] 刷新失败"),
        "unexpected error: {}",
        err
    );

    ok_handle.abort();
    fail_handle.abort();
}

#[tokio::test]
async fn test_emby_refresh_disabled_flag_filtering_and_empty_events() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/emby/Library/Media/Updated",
        post({
            let h = Arc::clone(&hits);
            move || {
                let h = Arc::clone(&h);
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::NO_CONTENT
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let base_srv = EmbyServerConfig {
        id: "emby-filter".into(),
        name: "FilterEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    };

    let strm_event = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/A/a.mkv".into(),
        local_path: "/strm/Movies/A/a.strm".into(),
        file_size: 100,
    }];
    let wash_event = vec![DownstreamChangeEvent {
        action: "wash_upgrade".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/B/b.mkv".into(),
        local_path: "/strm/Movies/B/b.strm".into(),
        file_size: 200,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Empty events slice must be a no-op
    let empty_logs = dispatcher
        .notify_emby_changes(std::slice::from_ref(&base_srv), &[], &[])
        .await;
    assert!(empty_logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Disabled server is skipped for notify_emby_changes and rejected for manual_force_refresh_emby
    let disabled_srv = EmbyServerConfig {
        enabled: false,
        ..base_srv.clone()
    };
    let disabled_logs = dispatcher
        .notify_emby_changes(std::slice::from_ref(&disabled_srv), &strm_event, &[])
        .await;
    assert!(disabled_logs.is_empty());
    assert!(dispatcher
        .manual_force_refresh_emby(
            std::slice::from_ref(&disabled_srv),
            None,
            "/strm/Movies/A",
            false,
            false,
        )
        .await
        .is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // refresh_on_strm=false suppresses regular strm create events
    let no_strm_srv = EmbyServerConfig {
        refresh_on_strm: false,
        ..base_srv.clone()
    };
    let no_strm_logs = dispatcher
        .notify_emby_changes(std::slice::from_ref(&no_strm_srv), &strm_event, &[])
        .await;
    assert!(no_strm_logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // refresh_on_wash=false suppresses wash_upgrade events
    let no_wash_srv = EmbyServerConfig {
        refresh_on_wash: false,
        ..base_srv
    };
    let no_wash_logs = dispatcher
        .notify_emby_changes(std::slice::from_ref(&no_wash_srv), &wash_event, &[])
        .await;
    assert!(no_wash_logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}
