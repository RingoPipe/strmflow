use super::super::*;
use crate::db::Database;
use crate::engine::incremental::PendingTaskDownstream;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::{IntegrationDispatcher, RcloneRefreshHint};
use crate::models::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_dispatch_pending_downstream_runs_stages_concurrently() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let emby_hits = Arc::new(AtomicUsize::new(0));
    let webhook_hits = Arc::new(AtomicUsize::new(0));
    let notify_hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    // All three downstream stages must reach the barrier simultaneously to prove concurrency.
    let concurrency_barrier = Arc::new(tokio::sync::Barrier::new(3));

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post({
                let h = emby_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/webhook",
            post({
                let h = webhook_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/notify",
            post({
                let h = notify_hits.clone();
                let cur = in_flight.clone();
                let max = max_in_flight.clone();
                let barrier = concurrency_barrier.clone();
                move || async move {
                    let active = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(active, Ordering::SeqCst);
                    let _ = tokio::time::timeout(Duration::from_secs(5), barrier.wait()).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "e1".into(),
        name: "EmbyMain".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "w1".into(),
        name: "HookMain".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "NotifyMain".into();
    cfg.custom_notify.url = format!("{}/notify", base_url);

    let item = PendingTaskDownstream {
        cfg,
        task_name: "TaskConcurrent".into(),
        drive_id: "drv-1".into(),
        protected_roots: vec!["/strm/Movies".into()],
        downstream_events: vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/Demo (2026)/Demo.mkv".into(),
            local_path: "/strm/Movies/Demo (2026)/Demo.strm".into(),
            file_size: 1024,
        }],
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步报告".into(),
        stats: SyncExecutionStats {
            task_id: "t1".into(),
            task_name: "TaskConcurrent".into(),
            mode: "incremental".into(),
            duration_ms: 42,
            strm_created: 1,
            ..Default::default()
        },
        extra_broadcasts: Vec::new(),
    };

    tokio::time::timeout(
        Duration::from_secs(5),
        coord.dispatch_pending_downstream(vec![item]),
    )
    .await
    .expect("post-sync Emby, webhook, and notification stages must run concurrently");

    server_handle.abort();

    assert_eq!(
        max_in_flight.load(Ordering::SeqCst),
        3,
        "Emby, webhook, and notification stages must all overlap in flight"
    );
    assert_eq!(emby_hits.load(Ordering::SeqCst), 1);
    assert_eq!(webhook_hits.load(Ordering::SeqCst), 1);
    assert_eq!(notify_hits.load(Ordering::SeqCst), 1);

    let logs: Vec<_> = coord.log_ring.lock().iter().cloned().collect();
    let emby_pos = logs
        .iter()
        .position(|l| l.scope == "Emby")
        .expect("Emby log emitted");
    let webhook_pos = logs
        .iter()
        .position(|l| l.scope == "Webhook")
        .expect("Webhook log emitted");
    assert!(
        emby_pos < webhook_pos,
        "Emby logs must be emitted before Webhook logs"
    );
}

#[tokio::test]
async fn test_dispatch_pending_downstream_preserves_emby_raw_count_and_webhook_payloads() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let emby_payloads: Arc<parking_lot::Mutex<Vec<serde_json::Value>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));
    let webhook_payloads: Arc<parking_lot::Mutex<Vec<serde_json::Value>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post({
                let store = emby_payloads.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    store.lock().push(body);
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/webhook",
            post({
                let store = webhook_payloads.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    store.lock().push(body);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "e1".into(),
        name: "EmbyMain".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "w1".into(),
        name: "HookMain".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });

    // 6 raw events collapse to 2 optimized events (1 folder create + 1 standalone delete).
    let raw_events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: "/Drive/Anime/Show".into(),
            local_path: "/strm/Anime/Show".into(),
            file_size: 0,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E01.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E01.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E02.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E02.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/poster.jpg".into(),
            local_path: "/strm/Anime/Show/poster.jpg".into(),
            file_size: 200,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Anime/Show/Season 1/E03.mkv".into(),
            local_path: "/strm/Anime/Show/Season 1/E03.strm".into(),
            file_size: 1000,
        },
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/Old.mkv".into(),
            local_path: "/strm/Movies/Old.strm".into(),
            file_size: 0,
        },
    ];

    let item = PendingTaskDownstream {
        cfg,
        task_name: "TaskParity".into(),
        drive_id: "drv-1".into(),
        protected_roots: vec!["/strm/Anime".into(), "/strm/Movies".into()],
        downstream_events: raw_events,
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步报告".into(),
        stats: SyncExecutionStats::default(),
        extra_broadcasts: Vec::new(),
    };

    coord.dispatch_pending_downstream(vec![item]).await;
    server_handle.abort();

    let emby_bodies = emby_payloads.lock().clone();
    assert_eq!(emby_bodies.len(), 1);
    let updates = emby_bodies[0]["Updates"].as_array().unwrap();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["Path"], "/strm/Movies/Old.strm");
    assert_eq!(updates[0]["UpdateType"], "Deleted");
    assert_eq!(updates[1]["Path"], "/strm/Anime/Show");
    assert_eq!(updates[1]["UpdateType"], "Created");

    let webhook_bodies = webhook_payloads.lock().clone();
    assert_eq!(webhook_bodies.len(), 1);
    let changes = webhook_bodies[0]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["local_path"], "/strm/Movies/Old.strm");
    assert_eq!(changes[1]["local_path"], "/strm/Anime/Show");

    let logs: Vec<_> = coord.log_ring.lock().iter().cloned().collect();
    let emby_log = logs
        .iter()
        .find(|l| l.scope == "Emby")
        .expect("Emby summary log emitted");
    assert!(
        emby_log.message.contains("2 条变更 / 原始 6 条"),
        "expected raw_event_count=6 in Emby log, got: {}",
        emby_log.message
    );
}

#[tokio::test]
async fn test_incremental_rclone_and_alist_overlap_in_barrier_and_deferred_paths() {
    use axum::{http::StatusCode, routing::post, Router};

    let _tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&_tmp_dir.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let alist_hits = Arc::new(AtomicUsize::new(0));
    let both_in_flight = Arc::new(AtomicUsize::new(0));
    let max_combined_in_flight = Arc::new(AtomicUsize::new(0));

    let rc_hits_c = rclone_hits.clone();
    let rc_cur = both_in_flight.clone();
    let rc_max = max_combined_in_flight.clone();
    let rc_app = Router::new().route(
        "/vfs/refresh",
        post(move || {
            let h = rc_hits_c.clone();
            let cur = rc_cur.clone();
            let mx = rc_max.clone();
            async move {
                let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                mx.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(200)).await;
                cur.fetch_sub(1, Ordering::SeqCst);
                h.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    let rc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rc_addr = rc_listener.local_addr().unwrap();
    let rc_handle = tokio::spawn(async move {
        let _ = axum::serve(rc_listener, rc_app).await;
    });

    let al_hits_c = alist_hits.clone();
    let al_cur = both_in_flight.clone();
    let al_max = max_combined_in_flight.clone();
    let al_app = Router::new().route(
        "/api/fs/list",
        post(move || {
            let h = al_hits_c.clone();
            let cur = al_cur.clone();
            let mx = al_max.clone();
            async move {
                let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                mx.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(400)).await;
                cur.fetch_sub(1, Ordering::SeqCst);
                h.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    let al_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let al_addr = al_listener.local_addr().unwrap();
    let al_handle = tokio::spawn(async move {
        let _ = axum::serve(al_listener, al_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 1;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".into(),
        name: "RC-Barrier".into(),
        enabled: true,
        host: format!("http://{}", rc_addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al1".into(),
        name: "AL-Barrier".into(),
        enabled: true,
        host: format!("http://{}", al_addr),
        token: String::new(),
        timeout_seconds: 15,
        regex_mappings: vec![],
        mappings: vec![],
    });

    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Overlap (2026)/Overlap.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];
    let alist_paths = vec![("/Movies/Overlap (2026)/Overlap.mkv".to_string(), false)];

    // Barrier path: hold drive_incremental_locks while drive_locks remains free,
    //    and verify Rclone (180ms + 1000ms wait) overlaps with AList (350ms).
    let inc_lock = coord.incremental_lock_for_drive("drv_overlap");
    let inc_guard = inc_lock.lock().await;
    assert!(coord
        .incremental_lock_for_drive("drv_overlap")
        .try_lock()
        .is_err());
    assert!(coord.lock_for_drive("drv_overlap").try_lock().is_ok());

    tokio::time::timeout(
        Duration::from_secs(10),
        coord.dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, true, None),
    )
    .await
    .expect("barrier refresh dispatch should complete well within timeout")
    .unwrap();
    drop(inc_guard);

    assert_eq!(rclone_hits.load(Ordering::SeqCst), 1);
    assert_eq!(alist_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        max_combined_in_flight.load(Ordering::SeqCst),
        2,
        "barrier path must run notify_rclone and notify_alist concurrently"
    );

    // Deferred path: verify Rclone and AList overlap without rclone_wait_seconds.
    max_combined_in_flight.store(0, Ordering::SeqCst);
    tokio::time::timeout(
        Duration::from_secs(10),
        coord.dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, false, None),
    )
    .await
    .expect("deferred refresh dispatch should complete well within timeout")
    .unwrap();

    rc_handle.abort();
    al_handle.abort();

    assert_eq!(rclone_hits.load(Ordering::SeqCst), 2);
    assert_eq!(alist_hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        max_combined_in_flight.load(Ordering::SeqCst),
        2,
        "deferred path must run notify_rclone and notify_alist concurrently"
    );
}
