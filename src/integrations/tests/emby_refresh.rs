use super::super::*;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
            id: format!("emby_{}", i),
            name: format!("Emby-{}", i),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "test-key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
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
            id: format!("srv-{}", idx + 1),
            name: format!("Emby-{}", idx + 1),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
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
    let t0 = Instant::now();
    let logs = dispatcher
        .notify_emby_changes(&servers, &events, &["/strm/Movies".into()])
        .await;
    let elapsed = t0.elapsed();

    assert!(
        elapsed < Duration::from_millis(1500),
        "2 servers with 1s delay + 4 refresh items (80ms each) must overlap (<1.5s), took {:?}",
        elapsed
    );
    assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
    assert_eq!(logs.len(), 4);
    assert!(logs[0].contains("Emby-1"));
    assert!(logs[1].contains("ItemId=[item-1,item-2,item-3,item-4]"));
    assert!(logs[2].contains("Emby-2"));
    assert!(logs[3].contains("ItemId=[item-1,item-2,item-3,item-4]"));

    // Verify manual_force_refresh_emby also runs servers & per-item refreshes concurrently
    item_refresh_hits.store(0, Ordering::SeqCst);
    let t1 = Instant::now();
    let manual_logs = dispatcher
        .manual_force_refresh_emby(
            &servers,
            None,
            "/strm/Movies/Demo (2026)/Demo.strm",
            false,
            true,
        )
        .await
        .unwrap();
    let manual_elapsed = t1.elapsed();

    for h in handles {
        h.abort();
    }

    assert!(
        manual_elapsed < Duration::from_millis(300),
        "manual_force_refresh_emby across 2 servers x 4 items (80ms each) must run concurrently (<300ms), took {:?}",
        manual_elapsed
    );
    assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
    assert_eq!(manual_logs.len(), 2);
    assert!(manual_logs[0].contains("Emby-1"));
    assert!(manual_logs[1].contains("Emby-2"));
}
