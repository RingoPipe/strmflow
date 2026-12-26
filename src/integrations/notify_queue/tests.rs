use super::super::emby::{specs_from_card, SpecsConsensus};
use super::super::notifications::EmbyMediaNotifyCard;
use super::super::IntegrationDispatcher;
use super::emby_batch::{
    finalize_flushed_emby_batch, DeferredEmbyEnrichment, EmbyAggregateKey, InFlightEmbyBatchGuard,
    PendingEmbyBatch,
};
use super::emby_merge::emby_aggregate_key;
use super::*;
use crate::models::AppConfig;
use axum::{http::StatusCode, routing::post, Router};
use parking_lot::Mutex;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tracing_subscriber::layer::SubscriberExt;

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Default)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn parse_metric_value(snapshot: &str, metric_name: &str, labels: &[(&str, &str)]) -> f64 {
    for line in snapshot.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((head, val_str)) = line.rsplit_once(' ') else {
            continue;
        };
        if labels.is_empty() {
            if head == metric_name {
                return val_str.parse::<f64>().unwrap_or(0.0);
            }
            continue;
        }
        let Some(rest) = head.strip_prefix(metric_name) else {
            continue;
        };
        if !rest.starts_with('{') || !rest.ends_with('}') {
            continue;
        }
        let inner = &rest[1..rest.len() - 1];
        if labels
            .iter()
            .all(|(k, v)| inner.contains(&format!(r#"{}="{}""#, k, v)))
        {
            return val_str.parse::<f64>().unwrap_or(0.0);
        }
    }
    0.0
}

fn custom_notify_config(url: String, window_secs: u64) -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.telegram.emby_aggregate_window_secs = window_secs;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MockNotify".to_string();
    cfg.custom_notify.url = url;
    cfg.custom_notify.method = "POST".to_string();
    cfg.custom_notify.body_template =
        r#"{"title":"{{title}}","content":"{{content}}"}"#.to_string();
    cfg
}

#[test]
fn test_format_episode_set_collapses_contiguous_ranges() {
    let eps = BTreeSet::from([1, 2, 3, 5, 7, 8]);
    assert_eq!(format_episode_set(1, &eps), "S01 E01-E03, E05, E07-E08");

    let single = BTreeSet::from([9]);
    assert_eq!(format_episode_set(2, &single), "S02 E09");
}

#[tokio::test]
async fn test_emby_debounce_batch_consensus_keeps_homogeneous_and_omits_conflicting_specs() {
    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.notify_emby_event = true;
    cfg.telegram.emby_aggregate_window_secs = 2;

    let mk_card = |ep: u32, res: &str, src: &str, codec: &str, grp: &str| EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "冰剑的魔术师".into(),
        episode_label: format!("S02 E{:02}", ep),
        series_id: "series-consensus-1".into(),
        season_number: Some(2),
        episode_numbers: vec![ep],
        resolution: res.into(),
        media_source: src.into(),
        video_codec: codec.into(),
        release_group: grp.into(),
        ..Default::default()
    };

    let disp = IntegrationDispatcher::new().unwrap();
    let (_shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (_flush_tx, mut flush_rx) = watch::channel(false);
    let key = EmbyAggregateKey {
        server_key: String::new(),
        series_key: "sid:series-consensus-1".into(),
        season_number: 2,
    };

    // Homogeneous batch: 1080p WEB-DL LoliHouse across E01 + E02 -> preserved.
    let mut c1 = SpecsConsensus::default();
    let card_a = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
    let card_b = mk_card(2, "1080p", "WEB-DL", "HEVC", "LoliHouse");
    c1.fold(&specs_from_card(&card_a));
    c1.fold(&specs_from_card(&card_b));
    let batch_same = PendingEmbyBatch {
        cfg: cfg.clone(),
        proxy_client: disp.lan_client.clone(),
        card: card_a,
        specs_consensus: c1,
        episodes: BTreeSet::from([1, 2]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: None,
    };
    let (_, _, out_same) = finalize_flushed_emby_batch(
        &disp,
        &key,
        batch_same,
        false,
        &mut shutdown_rx,
        &mut flush_rx,
    )
    .await;
    assert_eq!(out_same.episode_label, "S02 E01-E02");
    assert_eq!(out_same.resolution, "1080p");
    assert_eq!(out_same.media_source, "WEB-DL");
    assert_eq!(out_same.video_codec, "HEVC");
    assert_eq!(out_same.release_group, "LoliHouse");
    assert!(!out_same.suppress_path_spec_fallback);

    // Mixed release groups, same resolution -> keeps 1080p WEB-DL, omits release_group.
    let mut c2 = SpecsConsensus::default();
    let card_c = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
    let card_d = mk_card(2, "1080p", "WEB-DL", "HEVC", "NC-Raws");
    c2.fold(&specs_from_card(&card_c));
    c2.fold(&specs_from_card(&card_d));
    let batch_diff_grp = PendingEmbyBatch {
        cfg: cfg.clone(),
        proxy_client: disp.lan_client.clone(),
        card: card_c,
        specs_consensus: c2,
        episodes: BTreeSet::from([1, 2]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: None,
    };
    let (_, _, out_diff_grp) = finalize_flushed_emby_batch(
        &disp,
        &key,
        batch_diff_grp,
        false,
        &mut shutdown_rx,
        &mut flush_rx,
    )
    .await;
    assert_eq!(out_diff_grp.resolution, "1080p");
    assert_eq!(out_diff_grp.media_source, "WEB-DL");
    assert_eq!(out_diff_grp.release_group, "");
    assert!(out_diff_grp.suppress_path_spec_fallback);

    // Mixed resolutions, same group -> clears all quality fields, preserves release_group.
    let mut c3 = SpecsConsensus::default();
    let card_e = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
    let card_f = mk_card(2, "2160p", "WEB-DL", "HEVC", "LoliHouse");
    c3.fold(&specs_from_card(&card_e));
    c3.fold(&specs_from_card(&card_f));
    let batch_diff_res = PendingEmbyBatch {
        cfg,
        proxy_client: disp.lan_client.clone(),
        card: card_e,
        specs_consensus: c3,
        episodes: BTreeSet::from([1, 2]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: None,
    };
    let (_, _, out_diff_res) = finalize_flushed_emby_batch(
        &disp,
        &key,
        batch_diff_res,
        false,
        &mut shutdown_rx,
        &mut flush_rx,
    )
    .await;
    assert_eq!(out_diff_res.resolution, "");
    assert_eq!(out_diff_res.media_source, "");
    assert_eq!(out_diff_res.video_codec, "");
    assert_eq!(out_diff_res.release_group, "LoliHouse");
    assert!(out_diff_res.suppress_path_spec_fallback);
}

static NOTIFY_QUEUE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn test_closing_notify_runtime_drops_last_sender_and_worker_exits_cleanly() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let (first_entered_tx, mut first_entered_rx) = watch::channel(false);
    let (release_tx, release_rx) = watch::channel(false);
    let delivered = Arc::new(AtomicUsize::new(0));
    let delivered_srv = Arc::clone(&delivered);

    let app = Router::new().route(
        "/notify",
        post(move || {
            let entered_tx = first_entered_tx.clone();
            let mut rel_rx = release_rx.clone();
            let count = Arc::clone(&delivered_srv);
            async move {
                let prev = count.fetch_add(1, Ordering::SeqCst);
                if prev == 0 {
                    let _ = entered_tx.send(true);
                    let _ = rel_rx.wait_for(|&v| v).await;
                }
                StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let snap_before = handle.render();
    let delivery_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "success")],
    );
    let closed_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_dropped_total",
        &[("reason", "queue_closed")],
    );

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let cfg = custom_notify_config(format!("http://{}/notify", addr), 0);

    dispatcher.enqueue_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Job 1".into(),
        "Body 1".into(),
    );
    dispatcher.enqueue_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Job 2".into(),
        "Body 2".into(),
    );

    tokio::time::timeout(
        Duration::from_secs(2),
        first_entered_rx.wait_for(|&entered| entered),
    )
    .await
    .expect("worker should start delivering first job")
    .unwrap();

    let disp_drain = dispatcher.clone();
    let drain_task =
        tokio::spawn(async move { disp_drain.shutdown_drain(Duration::from_secs(3)).await });

    // Wait until shutdown_drain has latched closed and dropped queue_tx while worker is in-flight.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if dispatcher.is_notify_closed() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("shutdown_drain should close notify runtime");

    // Enqueueing after close must not spawn a new worker and must record queue_closed drop.
    dispatcher.enqueue_notification(
        cfg,
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Job 3".into(),
        "Body 3".into(),
    );
    assert!(dispatcher
        .notify_runtime
        .worker
        .lock()
        .worker_handle
        .is_none());

    release_tx.send(true).unwrap();

    let drained = tokio::time::timeout(Duration::from_secs(3), drain_task)
        .await
        .expect("worker should exit cleanly without abort once sender is dropped")
        .unwrap();
    assert!(drained);
    assert_eq!(delivered.load(Ordering::SeqCst), 2);

    let snap_after = handle.render();
    let delivery_after = parse_metric_value(
        &snap_after,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "success")],
    );
    let closed_after = parse_metric_value(
        &snap_after,
        "strmflow_notify_dropped_total",
        &[("reason", "queue_closed")],
    );
    assert!(delivery_after - delivery_before >= 2.0);
    assert!(closed_after - closed_before >= 1.0);
}

#[tokio::test]
async fn test_emby_debounce_flushes_immediately_on_shutdown_signal() {
    let (delivered_tx, mut delivered_rx) = watch::channel(false);
    let received_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
    let received_srv = Arc::clone(&received_bodies);

    let app = Router::new().route(
        "/notify",
        post(move |body: String| {
            let done_tx = delivered_tx.clone();
            let bodies = Arc::clone(&received_srv);
            async move {
                bodies.lock().push(body);
                let _ = done_tx.send(true);
                StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let cfg = custom_notify_config(format!("http://{}/notify", addr), 30);

    for ep in [1u32, 2u32] {
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Test Series".to_string(),
            series_id: "series-42".to_string(),
            season_number: Some(1),
            episode_numbers: vec![ep],
            ..Default::default()
        };
        dispatcher.enqueue_emby_media_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            card,
        );
    }

    let started = Instant::now();
    shutdown_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(2), delivered_rx.wait_for(|&done| done))
        .await
        .expect("debounced Emby batch should flush immediately on shutdown instead of sleeping")
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "debounce flush took too long: {:?}",
        started.elapsed()
    );

    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    let bodies = received_bodies.lock().clone();
    assert_eq!(bodies.len(), 1);
    assert!(
        bodies[0].contains("S01 E01-E02"),
        "expected merged episode range in flushed payload, got: {}",
        bodies[0]
    );
}

#[tokio::test]
async fn test_notify_queue_overflow_records_metrics_and_accurate_warning() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let (first_entered_tx, mut first_entered_rx) = watch::channel(false);
    let (release_tx, release_rx) = watch::channel(false);
    let delivered = Arc::new(AtomicUsize::new(0));
    let delivered_srv = Arc::clone(&delivered);

    let app = Router::new().route(
        "/notify",
        post(move || {
            let entered_tx = first_entered_tx.clone();
            let mut rel_rx = release_rx.clone();
            let count = Arc::clone(&delivered_srv);
            async move {
                let prev = count.fetch_add(1, Ordering::SeqCst);
                if prev == 0 {
                    let _ = entered_tx.send(true);
                    let _ = rel_rx.wait_for(|&v| v).await;
                }
                StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let snap_before = handle.render();
    let dropped_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_dropped_total",
        &[("reason", "queue_full")],
    );

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_notify_queue_capacity(1);
    let cfg = custom_notify_config(format!("http://{}/notify", addr), 0);

    dispatcher.enqueue_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "InFlight".into(),
        "Body".into(),
    );
    tokio::time::timeout(
        Duration::from_secs(2),
        first_entered_rx.wait_for(|&entered| entered),
    )
    .await
    .expect("worker should pick up first job")
    .unwrap();

    // Fill the single-slot buffer, then trigger overflow on the incoming job.
    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
    let _log_guard = tracing::subscriber::set_default(subscriber);

    dispatcher.enqueue_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Queued".into(),
        "Body".into(),
    );
    let depth_when_full = parse_metric_value(&handle.render(), "strmflow_notify_queue_depth", &[]);
    assert!(
        depth_when_full >= 1.0,
        "expected strmflow_notify_queue_depth >= 1 when queue is full, got {}",
        depth_when_full
    );

    dispatcher.enqueue_notification(
        cfg,
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Overflow".into(),
        "Body".into(),
    );

    let snap_after_overflow = handle.render();
    let dropped_after = parse_metric_value(
        &snap_after_overflow,
        "strmflow_notify_dropped_total",
        &[("reason", "queue_full")],
    );
    assert!(
        dropped_after - dropped_before >= 1.0,
        "expected strmflow_notify_dropped_total{{reason=\"queue_full\"}} to increment"
    );

    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("Notification dispatch queue is full; dropping incoming message"),
        "expected accurate overflow warning log, got: {}",
        logs
    );
    assert!(
        !logs.contains("oldest"),
        "overflow warning must not claim oldest message was dropped: {}",
        logs
    );

    release_tx.send(true).unwrap();
    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    assert_eq!(delivered.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_notify_queue_depth_never_underflows_under_concurrent_send_and_recv() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_notify_queue_capacity(64);
    let cfg = AppConfig::default();

    let mut producers = tokio::task::JoinSet::new();
    for producer_id in 0..4usize {
        let disp = dispatcher.clone();
        let cfg = cfg.clone();
        producers.spawn(async move {
            for i in 0..100usize {
                disp.enqueue_notification(
                    cfg.clone(),
                    disp.lan_client.clone(),
                    "sync_task".into(),
                    format!("P{}-{}", producer_id, i),
                    "Body".into(),
                );
                let observed = disp.notify_runtime.queue_depth.load(Ordering::Acquire);
                assert!(
                    observed <= disp.notify_runtime.queue_capacity + 4,
                    "queue_depth underflowed or corrupted: {}",
                    observed
                );
                tokio::task::yield_now().await;
            }
        });
    }

    while let Some(res) = producers.join_next().await {
        res.unwrap();
    }

    assert!(dispatcher.shutdown_drain(Duration::from_secs(5)).await);
    assert_eq!(
        dispatcher
            .notify_runtime
            .queue_depth
            .load(Ordering::Acquire),
        0
    );
}

#[tokio::test]
async fn test_debounced_emby_batches_are_isolated_by_source_server() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let received_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
    let received_srv = Arc::clone(&received_bodies);
    let (count_tx, mut count_rx) = watch::channel(0usize);

    let app = Router::new().route(
        "/notify",
        post(move |body: String| {
            let bodies = Arc::clone(&received_srv);
            let tx = count_tx.clone();
            async move {
                let len = {
                    let mut guard = bodies.lock();
                    guard.push(body);
                    guard.len()
                };
                let _ = tx.send(len);
                StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let mut cfg = custom_notify_config(format!("http://{}/notify", addr), 30);
    cfg.emby_servers = vec![
        crate::models::EmbyServerConfig {
            id: "emby-1".into(),
            name: "Primary".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: "https://primary.example.com".into(),
            api_key: "key-1".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        },
        crate::models::EmbyServerConfig {
            id: "emby-2".into(),
            name: "Secondary".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8097".into(),
            public_host: "https://secondary.example.com".into(),
            api_key: "key-2".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        },
    ];

    for (server_id, public_link, ep) in [
        ("emby-1", "https://primary.example.com", 1u32),
        ("emby-2", "https://secondary.example.com", 2u32),
    ] {
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Shared Show".to_string(),
            series_id: "series-99".to_string(),
            season_number: Some(1),
            episode_numbers: vec![ep],
            public_link: public_link.to_string(),
            ..Default::default()
        };
        dispatcher.enqueue_deferred_emby_media_notification(DeferredEmbyBatchInput {
            cfg: cfg.clone(),
            proxy_client: dispatcher.lan_client.clone(),
            card,
            payload: serde_json::json!({
                "Event": "library.new",
                "Item": {
                    "Id": format!("ep-{}", ep),
                    "SeriesId": "series-99",
                    "Type": "Episode",
                    "Name": format!("Episode {}", ep),
                    "SeriesName": "Shared Show",
                    "ParentIndexNumber": 1,
                    "IndexNumber": ep
                }
            }),
            uploaded_image: None,
            db: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
            server_id_hint: Some(server_id.to_string()),
        });
    }

    shutdown_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(2), count_rx.wait_for(|&c| c >= 2))
        .await
        .expect("both server-scoped debounce batches must flush separately")
        .unwrap();

    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    let bodies = received_bodies.lock().clone();
    assert_eq!(
        bodies.len(),
        2,
        "simultaneous episodes from two Emby servers must not merge into one batch"
    );
    assert!(
        bodies
            .iter()
            .any(|b| b.contains("S01 E01") && b.contains("https://primary.example.com")),
        "expected primary server batch with S01 E01 and primary public_host, got: {:?}",
        bodies
    );
    assert!(
        bodies
            .iter()
            .any(|b| b.contains("S01 E02") && b.contains("https://secondary.example.com")),
        "expected secondary server batch with S01 E02 and secondary public_host, got: {:?}",
        bodies
    );
}

#[tokio::test]
async fn test_emby_debounce_uses_monotonic_sequence_tokens_across_recreated_batches() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.telegram.emby_aggregate_window_secs = 30;

    let card1 = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Seq Series".to_string(),
        series_id: "seq-series-1".to_string(),
        season_number: Some(1),
        episode_numbers: vec![1],
        ..Default::default()
    };
    let key = emby_aggregate_key(&card1, String::new()).expect("aggregate key");

    dispatcher.enqueue_emby_media_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        card1.clone(),
    );
    let first_seq = dispatcher
        .notify_runtime
        .emby_batches
        .lock()
        .get(&key)
        .expect("first batch")
        .generation;

    // Simulate the first batch being flushed before a new batch arrives for the same key.
    dispatcher.notify_runtime.emby_batches.lock().remove(&key);

    let card2 = EmbyMediaNotifyCard {
        episode_numbers: vec![2],
        ..card1
    };
    dispatcher.enqueue_emby_media_notification(cfg, dispatcher.lan_client.clone(), card2);
    let second_seq = dispatcher
        .notify_runtime
        .emby_batches
        .lock()
        .get(&key)
        .expect("second batch")
        .generation;

    assert!(
        second_seq > first_seq,
        "re-created batch sequence ({}) must be strictly greater than previous ({})",
        second_seq,
        first_seq
    );
    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn test_worker_logs_warning_on_failed_and_partial_deliveries() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route("/ok", post(|| async { StatusCode::OK }))
        .route(
            "/fail",
            post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/cgi-bin/webhook/send",
            post(|| async {
                (
                    StatusCode::OK,
                    r#"{"errcode":40001,"errmsg":"invalid credential"}"#,
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let snap_before = handle.render();
    let error_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "error")],
    );
    let partial_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "partial")],
    );

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
    let _log_guard = tracing::subscriber::set_default(subscriber);

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let err_cfg = custom_notify_config(format!("http://{}/fail", addr), 0);
    dispatcher.enqueue_notification(
        err_cfg,
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "ErrorTitle".into(),
        "ErrorBody".into(),
    );

    let mut partial_cfg = custom_notify_config(format!("http://{}/ok", addr), 0);
    partial_cfg.wechat.enabled = true;
    partial_cfg.wechat.mode = "webhook_bot".to_string();
    partial_cfg.wechat.proxy_url = format!("http://{}", addr);
    partial_cfg.wechat.bot_webhook_key = "secret-webhook-key-xyz".to_string();
    dispatcher.enqueue_notification(
        partial_cfg,
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "PartialTitle".into(),
        "PartialBody".into(),
    );

    assert!(dispatcher.shutdown_drain(Duration::from_secs(5)).await);

    let snap_after = handle.render();
    let error_after = parse_metric_value(
        &snap_after,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "error")],
    );
    let partial_after = parse_metric_value(
        &snap_after,
        "strmflow_notify_delivery_total",
        &[("job_kind", "generic"), ("outcome", "partial")],
    );
    assert!(error_after - error_before >= 1.0);
    assert!(partial_after - partial_before >= 1.0);

    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("Queued notification delivery completed with errors")
            && (logs.contains("outcome=\"error\"") || logs.contains("outcome=error")),
        "expected error outcome warning log, got: {}",
        logs
    );
    assert!(
        logs.contains("outcome=\"partial\"") || logs.contains("outcome=partial"),
        "expected partial outcome warning log, got: {}",
        logs
    );
    assert!(
        logs.contains("WeChat webhook_bot returned API error"),
        "expected structured WeChat API error warning log, got: {}",
        logs
    );
    assert!(
        !logs.contains("secret-webhook-key-xyz"),
        "webhook key must not appear in logs: {}",
        logs
    );
}

#[tokio::test]
async fn test_respawn_reaps_panicked_worker_handle_into_panic_metric() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let snap_before = handle.render();
    let panics_before = parse_metric_value(
        &snap_before,
        "strmflow_background_task_panics_total",
        &[("pool", "notify_worker")],
    );

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let (closed_tx, closed_rx) = mpsc::channel::<QueuedNotifyJob>(1);
    drop(closed_rx);
    let panicked_handle = tokio::spawn(async {
        panic!("simulated notify worker crash");
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        while !panicked_handle.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("simulated panicked worker should finish");

    {
        let mut state = dispatcher.notify_runtime.worker.lock();
        state.queue_tx = Some(closed_tx);
        state.worker_handle = Some(panicked_handle);
    }

    dispatcher.enqueue_notification(
        AppConfig::default(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Respawn".into(),
        "Body".into(),
    );

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let panics_now = parse_metric_value(
                &handle.render(),
                "strmflow_background_task_panics_total",
                &[("pool", "notify_worker")],
            );
            if panics_now - panics_before >= 1.0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("respawning worker should reap crashed worker handle into panic metric");

    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn test_finalize_flushed_emby_batch_falls_back_on_shutdown_during_enrichment() {
    let (hit_tx, mut hit_rx) = watch::channel(false);
    let app = Router::new().route(
        "/emby/Items",
        axum::routing::get(move || {
            let hit_tx = hit_tx.clone();
            async move {
                let _ = hit_tx.send(true);
                std::future::pending::<StatusCode>().await
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let disp = IntegrationDispatcher::new().unwrap();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (_flush_tx, mut flush_rx) = watch::channel(false);

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(crate::models::EmbyServerConfig {
        id: "emby-test".to_string(),
        name: "TestEmby".to_string(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });

    let card = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Stalling Series".to_string(),
        series_id: "series-stall-1".to_string(),
        season_number: Some(1),
        episode_numbers: vec![1],
        resolution: "1080p".to_string(),
        media_source: "WEB-DL".to_string(),
        video_codec: "HEVC".to_string(),
        release_group: "LoliHouse".to_string(),
        ..Default::default()
    };
    let mut consensus = SpecsConsensus::default();
    consensus.fold(&specs_from_card(&card));
    let key = EmbyAggregateKey {
        server_key: String::new(),
        series_key: "sid:series-stall-1".to_string(),
        season_number: 1,
    };
    let uploaded_bytes = vec![0xFFu8, 0xD8, 0xFF, 0xE0];
    let batch = PendingEmbyBatch {
        cfg,
        proxy_client: disp.lan_client.clone(),
        card,
        specs_consensus: consensus,
        episodes: BTreeSet::from([1, 2]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: Some(DeferredEmbyEnrichment {
            payload: serde_json::json!({
                "Event": "library.new",
                "Item": {
                    "Id": "ep-101",
                    "Type": "Episode",
                    "SeriesId": "series-stall-1",
                    "SeriesName": "Stalling Series",
                    "ParentIndexNumber": 1,
                    "IndexNumber": 1
                }
            }),
            uploaded_image: Some((uploaded_bytes.clone(), "image/jpeg")),
            db: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: Some(Duration::from_secs(5)),
            server_id_hint: None,
            extra_item_ids: Vec::new(),
        }),
    };

    let disp_clone = disp.clone();
    let key_clone = key.clone();
    let task = tokio::spawn(async move {
        finalize_flushed_emby_batch(
            &disp_clone,
            &key_clone,
            batch,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(2), hit_rx.wait_for(|&hit| hit))
        .await
        .expect("enrichment should reach stalling Emby endpoint")
        .unwrap();

    let started = Instant::now();
    shutdown_tx.send(true).unwrap();

    let (_, _, fallback_card) = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("enrichment should cancel promptly on shutdown")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        fallback_card.poster_bytes.as_deref(),
        Some(uploaded_bytes.as_slice())
    );
    assert_eq!(fallback_card.poster_content_type, Some("image/jpeg"));
    assert_eq!(fallback_card.resolution, "1080p");
    assert_eq!(fallback_card.episode_label, "S01 E01-E02");
    assert_eq!(fallback_card.episode_numbers, vec![1, 2]);
}

#[tokio::test]
async fn test_inflight_emby_batch_drop_guard_records_shutdown_timeout_metric_and_log() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let snap_before = handle.render();
    let dropped_before = parse_metric_value(
        &snap_before,
        "strmflow_notify_dropped_total",
        &[("reason", "shutdown_timeout")],
    );

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
    let _log_guard = tracing::subscriber::set_default(subscriber);

    let disp = IntegrationDispatcher::new().unwrap();
    let key = EmbyAggregateKey {
        server_key: String::new(),
        series_key: "sid:abort-guard-1".to_string(),
        season_number: 3,
    };
    let mk_batch = || PendingEmbyBatch {
        cfg: AppConfig::default(),
        proxy_client: disp.lan_client.clone(),
        card: EmbyMediaNotifyCard::default(),
        specs_consensus: SpecsConsensus::default(),
        episodes: BTreeSet::from([1, 2]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: None,
    };

    // Disarmed guard must not record a drop.
    {
        let batch = mk_batch();
        let mut disarmed_guard = InFlightEmbyBatchGuard::new(&key, &batch);
        disarmed_guard.disarm();
    }
    let dropped_after_disarmed = parse_metric_value(
        &handle.render(),
        "strmflow_notify_dropped_total",
        &[("reason", "shutdown_timeout")],
    );
    assert_eq!(dropped_after_disarmed, dropped_before);

    // Armed guard dropped by task abort must record shutdown_timeout drop and warn.
    let (entered_tx, mut entered_rx) = watch::channel(false);
    let aborted_task = tokio::spawn({
        let key = key.clone();
        let batch = mk_batch();
        async move {
            let _guard = InFlightEmbyBatchGuard::new(&key, &batch);
            let _ = entered_tx.send(true);
            std::future::pending::<()>().await;
        }
    });
    tokio::time::timeout(Duration::from_secs(2), entered_rx.wait_for(|&v| v))
        .await
        .expect("task should arm drop guard")
        .unwrap();
    aborted_task.abort();
    let _ = aborted_task.await;

    let dropped_after_abort = parse_metric_value(
        &handle.render(),
        "strmflow_notify_dropped_total",
        &[("reason", "shutdown_timeout")],
    );
    assert!(
        dropped_after_abort - dropped_before >= 1.0,
        "expected shutdown_timeout drop metric to increment"
    );

    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("Aborted in-flight Emby notification batch before enqueueing"),
        "expected abort warning log, got: {}",
        logs
    );
}

#[tokio::test]
async fn test_finalize_flushed_emby_batch_preserves_multiversion_suppression_and_extra_pathless_payloads(
) {
    use axum::{
        extract::{Path, Query},
        routing::get,
        Json,
    };
    use std::collections::HashMap;

    // Verify merge_emby_cards never copies incoming specs into cleared suppressed fields.
    let mut suppressed_base = EmbyMediaNotifyCard {
        resolution: "1080p".into(),
        release_group: String::new(),
        suppress_path_spec_fallback: true,
        ..Default::default()
    };
    let raw_incoming = EmbyMediaNotifyCard {
        resolution: "1080p".into(),
        release_group: "LoliHouse".into(),
        overview: "Synced overview".into(),
        ..Default::default()
    };
    merge_emby_cards(&mut suppressed_base, &raw_incoming);
    assert_eq!(suppressed_base.overview, "Synced overview");
    assert_eq!(suppressed_base.release_group, "");
    assert!(suppressed_base.suppress_path_spec_fallback);

    let items_calls = Arc::new(AtomicUsize::new(0));
    let batch_ids_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let ancestors_ids_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let virtual_folders_calls = Arc::new(AtomicUsize::new(0));
    let mp_recognize_calls = Arc::new(AtomicUsize::new(0));
    let items_calls_srv = Arc::clone(&items_calls);
    let batch_ids_srv = Arc::clone(&batch_ids_seen);
    let ancestors_ids_srv = Arc::clone(&ancestors_ids_seen);
    let virtual_folders_srv = Arc::clone(&virtual_folders_calls);
    let mp_recognize_srv = Arc::clone(&mp_recognize_calls);

    let app = Router::new()
        .route(
            "/emby/Items",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let items_calls = Arc::clone(&items_calls_srv);
                let batch_ids_seen = Arc::clone(&batch_ids_srv);
                async move {
                    items_calls.fetch_add(1, Ordering::SeqCst);
                    let ids = q.get("Ids").cloned().unwrap_or_default();
                    batch_ids_seen.lock().push(ids.clone());
                    let mut items = Vec::new();
                    if ids.contains("ep-mv-flush") {
                        items.push(serde_json::json!({
                            "Id": "ep-mv-flush",
                            "Type": "Episode",
                            "MediaSources": [
                                { "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm" },
                                { "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.NC-Raws.strm" }
                            ]
                        }));
                    }
                    if ids.contains("ep-pathless-1") {
                        items.push(serde_json::json!({
                            "Id": "ep-pathless-1",
                            "Type": "Episode",
                            "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
                        }));
                    }
                    if ids.contains("ep-pathless-2") {
                        items.push(serde_json::json!({
                            "Id": "ep-pathless-2",
                            "Type": "Episode",
                            "Path": "/mnt/anime/Show/Season 1/Show S01E02 1080p.WEB-DL.HEVC.LoliHouse.strm"
                        }));
                    }
                    if ids.contains("ep-pathless-3") {
                        items.push(serde_json::json!({
                            "Id": "ep-pathless-3",
                            "Type": "Episode",
                            "Path": "/mnt/anime/Show/Season 1/Show S01E03 1080p.WEB-DL.HEVC.NC-Raws.strm"
                        }));
                    }
                    Json(serde_json::json!({ "Items": items }))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Ancestors",
            get(move |Path(id): Path<String>| {
                let ancestors_ids_seen = Arc::clone(&ancestors_ids_srv);
                async move {
                    ancestors_ids_seen.lock().push(id);
                    Json(serde_json::json!([{
                        "Type": "CollectionFolder",
                        "Name": "Anime"
                    }]))
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(move || {
                let virtual_folders_calls = Arc::clone(&virtual_folders_srv);
                async move {
                    virtual_folders_calls.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!([]))
                }
            }),
        )
        .route(
            "/api/v1/media/recognize",
            get(move || {
                let mp_recognize_calls = Arc::clone(&mp_recognize_srv);
                async move {
                    mp_recognize_calls.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "meta_info": {},
                        "media_info": {}
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let disp = IntegrationDispatcher::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.telegram.emby_aggregate_window_secs = 2;
    cfg.telegram.emby_poster_style = "none".into();
    cfg.moviepilot = crate::models::MoviePilotConfig {
        enabled: true,
        host: format!("http://{}", addr),
        api_key: "mp-key".into(),
        enable_recognize_fallback: true,
        timeout_seconds: 5,
        ..Default::default()
    };
    cfg.emby_servers = vec![crate::models::EmbyServerConfig {
        id: "srv-flush-test".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    }];

    // Multi-version conflict detected during flush enrichment must not be overwritten by raw
    // webhook specs that were folded into batch.card / batch.specs_consensus on enqueue.
    let mv_payload = serde_json::json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-mv-flush",
            "SeriesId": "series-mv-flush",
            "Type": "Episode",
            "SeriesName": "Fate strange Fake",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
        }
    });
    let raw_card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "Fate strange Fake".into(),
        episode_label: "S01 E01".into(),
        series_id: "series-mv-flush".into(),
        item_id: "ep-mv-flush".into(),
        season_number: Some(1),
        episode_numbers: vec![1],
        item_path: "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm".into(),
        resolution: "1080p".into(),
        media_source: "WEB-DL".into(),
        video_codec: "HEVC".into(),
        release_group: "LoliHouse".into(),
        ..Default::default()
    };
    let mut mv_consensus = SpecsConsensus::default();
    mv_consensus.fold(&specs_from_card(&raw_card));
    let mv_batch = PendingEmbyBatch {
        cfg: cfg.clone(),
        proxy_client: disp.lan_client.clone(),
        card: raw_card,
        specs_consensus: mv_consensus,
        episodes: BTreeSet::from([1]),
        first_seen: Instant::now(),
        deadline: Instant::now(),
        generation: 1,
        enrichment: Some(DeferredEmbyEnrichment {
            payload: mv_payload,
            uploaded_image: None,
            db: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
            server_id_hint: Some("srv-flush-test".into()),
            extra_item_ids: Vec::new(),
        }),
    };
    let mv_key = EmbyAggregateKey {
        server_key: "srv-flush-test".into(),
        series_key: "sid:series-mv-flush".into(),
        season_number: 1,
    };
    let (_shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (_flush_tx, mut flush_rx) = watch::channel(false);
    let (_, _, out_mv) = finalize_flushed_emby_batch(
        &disp,
        &mv_key,
        mv_batch,
        false,
        &mut shutdown_rx,
        &mut flush_rx,
    )
    .await;
    assert_eq!(out_mv.resolution, "1080p");
    assert_eq!(out_mv.release_group, "");
    assert!(out_mv.suppress_path_spec_fallback);

    // Multiple pathless episodes enqueued in the same debounce window must have their extra
    // item IDs batch-queried in a single `/emby/Items?Ids=...` call on flush so conflicting
    // groups across E01-E03 are cleared without N+1 enrichment fanout.
    let mk_pathless_input = |ep: u32, ep_id: &str| {
        let payload = serde_json::json!({
            "Event": "library.new",
            "Item": {
                "Id": ep_id,
                "SeriesId": "series-pathless",
                "Type": "Episode",
                "SeriesName": "葬送的芙莉莲",
                "ParentIndexNumber": 1,
                "IndexNumber": ep
            }
        });
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            episode_label: format!("S01 E{:02}", ep),
            series_id: "series-pathless".into(),
            item_id: ep_id.into(),
            season_number: Some(1),
            episode_numbers: vec![ep],
            ..Default::default()
        };
        DeferredEmbyBatchInput {
            cfg: cfg.clone(),
            proxy_client: disp.lan_client.clone(),
            card,
            payload,
            uploaded_image: None,
            db: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
            server_id_hint: Some("srv-flush-test".into()),
        }
    };
    items_calls.store(0, Ordering::SeqCst);
    batch_ids_seen.lock().clear();
    ancestors_ids_seen.lock().clear();
    virtual_folders_calls.store(0, Ordering::SeqCst);
    mp_recognize_calls.store(0, Ordering::SeqCst);
    enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(1, "ep-pathless-1"));
    enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(2, "ep-pathless-2"));
    enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(3, "ep-pathless-3"));

    let (pathless_key, pathless_batch) = {
        let mut map = disp.notify_runtime.emby_batches.lock();
        let entry = map.drain().next().expect("expected pending pathless batch");
        entry
    };
    assert_eq!(
        pathless_batch
            .enrichment
            .as_ref()
            .map(|e| e.extra_item_ids.clone()),
        Some(vec![
            "ep-pathless-2".to_string(),
            "ep-pathless-3".to_string()
        ]),
        "extra pathless episode IDs must be retained"
    );
    let (_, _, out_pathless) = finalize_flushed_emby_batch(
        &disp,
        &pathless_key,
        pathless_batch,
        false,
        &mut shutdown_rx,
        &mut flush_rx,
    )
    .await;
    assert_eq!(
        items_calls.load(Ordering::SeqCst),
        2,
        "expected 1 primary enrichment call + 1 batched /emby/Items call for all extra IDs"
    );
    assert!(
        batch_ids_seen
            .lock()
            .iter()
            .any(|ids| ids == "ep-pathless-2,ep-pathless-3"),
        "expected extra IDs to be queried in a single batched Ids parameter, got: {:?}",
        batch_ids_seen.lock()
    );
    let ancestor_ids = ancestors_ids_seen.lock().clone();
    assert!(
        ancestor_ids.len() <= 1
            && !ancestor_ids
                .iter()
                .any(|id| id == "ep-pathless-2" || id == "ep-pathless-3"),
        "extra pathless episodes must not trigger /emby/Items/:id/Ancestors fanout, got: {:?}",
        ancestor_ids
    );
    assert!(
        virtual_folders_calls.load(Ordering::SeqCst) <= 1,
        "extra pathless episodes must not trigger /emby/Library/VirtualFolders fanout"
    );
    assert!(
        mp_recognize_calls.load(Ordering::SeqCst) <= 1,
        "extra pathless episodes must not trigger MoviePilot recognize fanout, got: {}",
        mp_recognize_calls.load(Ordering::SeqCst)
    );
    assert_eq!(out_pathless.episode_label, "S01 E01-E03");
    assert_eq!(out_pathless.resolution, "1080p");
    assert_eq!(out_pathless.media_source, "WEB-DL");
    assert_eq!(out_pathless.release_group, "");
    assert!(out_pathless.suppress_path_spec_fallback);
}

#[tokio::test]
async fn test_resolve_emby_local_roots_and_extra_item_id_dedup_and_cap() {
    let mut cfg = AppConfig::default();
    cfg.strm_defaults.default_strm_output_root = "  /srv/strm  ".to_string();
    assert_eq!(
        resolve_emby_local_roots(None, &cfg).await,
        vec!["/srv/strm".to_string()]
    );
    cfg.strm_defaults.default_strm_output_root = "   ".to_string();
    assert!(resolve_emby_local_roots(None, &cfg).await.is_empty());

    let disp = IntegrationDispatcher::new().unwrap();
    cfg.telegram.emby_aggregate_window_secs = 30;
    for idx in 0..25u32 {
        let ep_id = if idx == 2 {
            "ep-0".to_string()
        } else if idx == 3 {
            "ep-1".to_string()
        } else {
            format!("ep-{}", idx)
        };
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "Cap Show".into(),
            series_id: "series-cap".into(),
            season_number: Some(1),
            episode_numbers: vec![idx + 1],
            ..Default::default()
        };
        enqueue_deferred_emby_media_with_debounce(
            &disp,
            DeferredEmbyBatchInput {
                cfg: cfg.clone(),
                proxy_client: disp.lan_client.clone(),
                card,
                payload: serde_json::json!({ "Item": { "Id": ep_id } }),
                uploaded_image: None,
                db: None,
                blocking_fs_semaphore: None,
                local_cover_timeout: None,
                server_id_hint: None,
            },
        );
    }

    let extra_ids = {
        let map = disp.notify_runtime.emby_batches.lock();
        let batch = map.values().next().expect("pending batch");
        batch.enrichment.as_ref().unwrap().extra_item_ids.clone()
    };
    assert_eq!(extra_ids.len(), super::runtime::MAX_EXTRA_ENRICHMENT_IDS);
    assert!(!extra_ids.contains(&"ep-0".to_string()));
    assert_eq!(
        extra_ids.iter().filter(|id| *id == "ep-1").count(),
        1,
        "duplicate extra item IDs must be deduplicated"
    );
    assert!(disp.shutdown_drain(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn test_shutdown_drain_timeout_aborts_blocked_worker_and_resets_depth() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let (entered_tx, mut entered_rx) = watch::channel(false);
    let app = Router::new().route(
        "/stall",
        post(move || {
            let tx = entered_tx.clone();
            async move {
                let _ = tx.send(true);
                std::future::pending::<StatusCode>().await
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let cfg = custom_notify_config(format!("http://{}/stall", addr), 0);
    dispatcher.enqueue_notification(
        cfg.clone(),
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Stall1".into(),
        "Body".into(),
    );
    dispatcher.enqueue_notification(
        cfg,
        dispatcher.lan_client.clone(),
        "sync_task".into(),
        "Stall2".into(),
        "Body".into(),
    );
    tokio::time::timeout(
        Duration::from_secs(2),
        entered_rx.wait_for(|&entered| entered),
    )
    .await
    .expect("worker should enter stalling handler")
    .unwrap();

    let drained = dispatcher.shutdown_drain(Duration::from_millis(60)).await;
    assert!(
        !drained,
        "expected shutdown_drain to time out and abort blocked worker"
    );
    assert_eq!(
        dispatcher
            .notify_runtime
            .queue_depth
            .load(Ordering::Acquire),
        0
    );
    assert!(dispatcher.is_notify_closed());
}

#[test]
fn test_format_episode_set_handles_u32_max_without_overflow() {
    let eps = BTreeSet::from([u32::MAX - 1, u32::MAX]);
    assert_eq!(
        format_episode_set(1, &eps),
        format!("S01 E{}-E{}", u32::MAX - 1, u32::MAX)
    );
}

#[tokio::test]
async fn test_emby_debounce_during_shutdown_flushes_without_leaking_debounce_tasks() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let (_shutdown_tx, shutdown_rx) = watch::channel(true);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let mut cfg = AppConfig::default();
    cfg.telegram.emby_aggregate_window_secs = 30;

    let card = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Shutdown Race Show".to_string(),
        series_id: "series-shutdown-race".to_string(),
        season_number: Some(1),
        episode_numbers: vec![1],
        ..Default::default()
    };
    dispatcher.enqueue_emby_media_notification(cfg, dispatcher.lan_client.clone(), card);

    assert!(
        dispatcher.notify_runtime.debounce_tasks.lock().is_empty(),
        "debounce timer must not spawn a new task when shutdown is already active"
    );
    assert!(
        dispatcher.notify_runtime.emby_batches.lock().is_empty(),
        "pending batch must be flushed immediately rather than stranded"
    );
    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn test_emby_debounce_reuses_single_timer_and_bounds_pending_batches() {
    let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
    let received = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let received_srv = Arc::clone(&received);
    let app = Router::new().route(
        "/notify",
        post(move |body: String| {
            let received = Arc::clone(&received_srv);
            async move {
                received.lock().push(body);
                axum::http::StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher.notify_runtime.set_max_pending_emby_batches(2);

    let cfg = custom_notify_config(format!("http://{}/notify", addr), 30);

    // Multiple episodes for the same series/season reuse a single debounce timer task.
    for ep in 1..=5 {
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Series Alpha".to_string(),
            series_id: "series-alpha".to_string(),
            season_number: Some(1),
            episode_numbers: vec![ep],
            ..Default::default()
        };
        dispatcher.enqueue_emby_media_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            card,
        );
    }
    assert_eq!(dispatcher.notify_runtime.emby_batches.lock().len(), 1);
    assert_eq!(
        dispatcher.notify_runtime.debounce_tasks.lock().len(),
        1,
        "repeated upserts for the same key must not spawn extra debounce timers"
    );

    // Second distinct series fits within cap = 2.
    let card_b = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Series Beta".to_string(),
        series_id: "series-beta".to_string(),
        season_number: Some(1),
        episode_numbers: vec![1],
        ..Default::default()
    };
    dispatcher.enqueue_emby_media_notification(cfg.clone(), dispatcher.lan_client.clone(), card_b);
    assert_eq!(dispatcher.notify_runtime.emby_batches.lock().len(), 2);

    // Third distinct series exceeds cap = 2 and evicts+flushes the oldest batch early.
    let card_c = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Series Gamma".to_string(),
        series_id: "series-gamma".to_string(),
        season_number: Some(1),
        episode_numbers: vec![1],
        ..Default::default()
    };
    dispatcher.enqueue_emby_media_notification(cfg, dispatcher.lan_client.clone(), card_c);
    assert_eq!(
        dispatcher.notify_runtime.emby_batches.lock().len(),
        2,
        "pending Emby batches map must remain bounded at max_pending_emby_batches"
    );

    assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    let bodies = received.lock().clone();
    assert_eq!(
        bodies.len(),
        3,
        "all 3 batches (including evicted oldest) must be delivered, got: {:?}",
        bodies
    );
    assert!(bodies
        .iter()
        .any(|b| b.contains("Series Alpha") && b.contains("S01 E01-E05")));
    assert!(bodies.iter().any(|b| b.contains("Series Beta")));
    assert!(bodies.iter().any(|b| b.contains("Series Gamma")));

    server.abort();
}
