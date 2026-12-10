use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use strmflow::models::DriveRecord;
use tokio::sync::Notify;

fn sample_drive(watch_channel_id: &str, watch_expiration: Option<i64>) -> DriveRecord {
    DriveRecord {
        drive_id: "drv1".to_string(),
        account_id: "acc1".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Drive 1".to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok1".to_string(),
        watch_channel_id: watch_channel_id.to_string(),
        watch_resource_id: if watch_channel_id.is_empty() {
            String::new()
        } else {
            "res1".to_string()
        },
        watch_expiration,
        total_nodes: 100,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    }
}

#[tokio::test]
async fn test_in_flight_tracker_deduplicates_and_releases_on_completion_and_panic() {
    let tracker = InFlightJobTracker::default();
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let runs = Arc::new(AtomicUsize::new(0));

    // 1. Spawn a job and verify duplicate dispatches are skipped while it is running.
    let started_c = Arc::clone(&started);
    let release_c = Arc::clone(&release);
    let runs_c = Arc::clone(&runs);
    assert!(tracker.spawn_if_idle("full_sync:task1", async move {
        runs_c.fetch_add(1, Ordering::SeqCst);
        started_c.notify_one();
        release_c.notified().await;
    }));
    started.notified().await;

    assert!(!tracker.spawn_if_idle("full_sync:task1", async {}));
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Release the running job and wait for the drop guard to free the key.
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !tracker.active.lock().contains("full_sync:task1") {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("in-flight key should be released after completion");

    // 2. Verify a panicking task still releases its key via the drop guard.
    assert!(tracker.spawn_if_idle("full_sync:task1", async {
        panic!("simulated task panic");
    }));

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !tracker.active.lock().contains("full_sync:task1") {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("in-flight key should be released after task panic");

    // 3. Subsequent retry must succeed once the panic guard cleaned up.
    let retry_done = Arc::new(Notify::new());
    let retry_done_c = Arc::clone(&retry_done);
    assert!(tracker.spawn_if_idle("full_sync:task1", async move {
        retry_done_c.notify_one();
    }));
    tokio::time::timeout(Duration::from_secs(2), retry_done.notified())
        .await
        .expect("retry after panic should execute");
}

#[tokio::test]
async fn test_scheduler_ticks_remain_non_blocking_with_slow_jobs() {
    let tracker = InFlightJobTracker::default();
    let slow_release = Arc::new(Notify::new());
    let slow_starts = Arc::new(AtomicUsize::new(0));
    let fast_ticks = Arc::new(AtomicUsize::new(0));

    let mut ticker = tokio::time::interval(Duration::from_millis(20));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let started_at = Instant::now();
    for _ in 0..5 {
        ticker.tick().await;
        fast_ticks.fetch_add(1, Ordering::SeqCst);

        let slow_release_c = Arc::clone(&slow_release);
        let slow_starts_c = Arc::clone(&slow_starts);
        tracker.spawn_if_idle("inc_poll:drv1", async move {
            slow_starts_c.fetch_add(1, Ordering::SeqCst);
            slow_release_c.notified().await;
        });
    }
    let elapsed = started_at.elapsed();

    // All 5 ticks must complete promptly without waiting on the blocked job,
    // and the slow job must only have been started once across all 5 ticks.
    assert_eq!(fast_ticks.load(Ordering::SeqCst), 5);
    assert_eq!(slow_starts.load(Ordering::SeqCst), 1);
    assert!(
        elapsed < Duration::from_millis(500),
        "scheduler ticks blocked for {:?}",
        elapsed
    );

    // Once the slow job finishes, the key is released and can be dispatched again.
    slow_release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if !tracker.active.lock().contains("inc_poll:drv1") {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("slow job key should be released");

    let next_done = Arc::new(Notify::new());
    let next_done_c = Arc::clone(&next_done);
    assert!(tracker.spawn_if_idle("inc_poll:drv1", async move {
        next_done_c.notify_one();
    }));
    tokio::time::timeout(Duration::from_secs(2), next_done.notified())
        .await
        .expect("job should be re-dispatchable after completion");
}

#[test]
fn test_should_renew_watch_channel_aborts_when_stopped_or_already_renewed() {
    let now_ms = 1_700_000_000_000;

    // Expiring in 2 hours -> should renew.
    let expiring_soon = sample_drive("ch1", Some(now_ms + 2 * 3600 * 1000));
    assert!(should_renew_watch_channel(&expiring_soon, now_ms));

    // Stopped by API call before renewal task ran -> must abort.
    let stopped = sample_drive("", Some(now_ms + 2 * 3600 * 1000));
    assert!(!should_renew_watch_channel(&stopped, now_ms));

    // Expiration cleared -> must abort.
    let no_exp = sample_drive("ch1", None);
    assert!(!should_renew_watch_channel(&no_exp, now_ms));

    // Already renewed by API call (expires in 5 days) -> must abort.
    let already_renewed = sample_drive("ch2", Some(now_ms + 5 * 24 * 3600 * 1000));
    assert!(!should_renew_watch_channel(&already_renewed, now_ms));
}

#[test]
fn test_build_healthcheck_url_maps_unspecified_addresses() {
    assert_eq!(
        build_healthcheck_url("0.0.0.0:8686").unwrap(),
        "http://127.0.0.1:8686/readyz"
    );
    assert_eq!(
        build_healthcheck_url("[::]:8686").unwrap(),
        "http://[::1]:8686/readyz"
    );
    assert_eq!(
        build_healthcheck_url("127.0.0.1:9090").unwrap(),
        "http://127.0.0.1:9090/readyz"
    );
    assert!(build_healthcheck_url("not-a-socket-addr").is_err());
}

#[tokio::test]
async fn test_run_healthcheck_against_live_server_and_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("hc_live.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(strmflow::api::LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::LOGIN_VERIFY_CONCURRENCY,
        )),
        metrics_handle: strmflow::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: tmp.path().to_path_buf(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::BLOCKING_FS_CONCURRENCY,
        )),
        shutdown_rx: shutdown_rx.clone(),
    };
    let app = build_router(api_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (server_stop_tx, server_stop_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = server_stop_rx.await;
            })
            .await;
    });

    // 1. Healthy server -> run_healthcheck returns Ok(()).
    run_healthcheck(&addr.to_string())
        .await
        .expect("healthcheck should succeed against healthy server");

    // 2. Draining server (/readyz returns 503) -> run_healthcheck returns Err.
    shutdown_tx.send(true).unwrap();
    let err = run_healthcheck(&addr.to_string())
        .await
        .expect_err("healthcheck should fail with 503 during shutdown drain");
    assert!(err.to_string().contains("503"));

    // 3. Stopped server -> run_healthcheck returns Err.
    let _ = server_stop_tx.send(());
    server_handle.await.unwrap();
    assert!(
        run_healthcheck(&addr.to_string()).await.is_err(),
        "healthcheck should fail when server is unreachable"
    );
}

#[tokio::test]
async fn test_spawn_background_schedulers_exits_on_shutdown_signal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("sched_shutdown.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    let handle = spawn_background_schedulers(coord, shutdown_rx);
    tokio::task::yield_now().await;
    shutdown_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("background scheduler should exit promptly after shutdown signal")
        .expect("background scheduler task should not panic");
}
