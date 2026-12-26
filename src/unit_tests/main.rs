use crate::app::healthcheck::{build_healthcheck_url, run_healthcheck};
use crate::app::scheduler::{
    schedule_sqlite_maintenance, should_run_self_uploads_prune, should_run_wal_maintenance,
    spawn_background_schedulers, InFlightJobTracker, SqliteMaintenanceConfig,
    SqliteMaintenanceState,
};
use crate::app::shutdown::{
    checkpoint_wal_for_shutdown, compute_runtime_teardown_grace, drain_join_set,
    run_shutdown_teardown, serve_with_bounded_shutdown, shutdown_runtime_bounded, ShutdownBudgets,
    ShutdownTeardownContext, ShutdownTeardownReport,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{build_router, ApiState};
use strmflow::cli::CliArgs;
use strmflow::db::{Database, DEFAULT_SELF_UPLOAD_TTL_SECS};
use strmflow::engine::{should_renew_watch_channel, SyncCoordinator};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metrics::MetricsRuntimeOverrides;
use strmflow::models::DriveRecord;
use tokio::sync::Notify;
use tokio::time::{Instant, MissedTickBehavior};
use tracing_subscriber::EnvFilter;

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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

#[tokio::test]
async fn test_in_flight_tracker_deduplicates_and_releases_on_completion_and_panic() {
    let tracker = InFlightJobTracker::default();
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let runs = Arc::new(AtomicUsize::new(0));

    // Spawn a job and verify duplicate dispatches are skipped while it is running.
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

    // Verify a panicking task still releases its key via the drop guard.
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

    // Subsequent retry must succeed once the panic guard cleaned up.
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

    tokio::time::timeout(Duration::from_secs(2), async {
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
    })
    .await
    .expect("scheduler ticks must not block on slow in-flight job");

    // All 5 ticks must complete without waiting on the blocked job,
    // and the slow job must only have been started once across all 5 ticks.
    assert_eq!(fast_ticks.load(Ordering::SeqCst), 5);
    assert_eq!(slow_starts.load(Ordering::SeqCst), 1);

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
    assert_eq!(
        build_healthcheck_url("[::1]:9090").unwrap(),
        "http://[::1]:9090/readyz"
    );
    assert_eq!(
        build_healthcheck_url("192.168.1.50:8080").unwrap(),
        "http://192.168.1.50:8080/readyz"
    );
    assert_eq!(
        build_healthcheck_url("[2001:db8::1]:8686").unwrap(),
        "http://[2001:db8::1]:8686/readyz"
    );
    assert_eq!(
        build_healthcheck_url("127.0.0.1:0").unwrap(),
        "http://127.0.0.1:0/readyz"
    );
    assert_eq!(
        build_healthcheck_url("0.0.0.0:65535").unwrap(),
        "http://127.0.0.1:65535/readyz"
    );
    for invalid in [
        "not-a-socket-addr",
        "",
        "127.0.0.1",
        "localhost:8686",
        "127.0.0.1:70000",
        "::1:8686",
        "http://127.0.0.1:8686",
    ] {
        assert!(
            build_healthcheck_url(invalid).is_err(),
            "expected invalid listen address '{}' to fail",
            invalid
        );
    }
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
    )
    .with_disk_logging_disabled();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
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
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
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

    // Healthy server -> run_healthcheck returns Ok(()).
    run_healthcheck(&addr.to_string())
        .await
        .expect("healthcheck should succeed against healthy server");

    // Draining server (/readyz returns 503) -> run_healthcheck returns Err.
    shutdown_tx.send(true).unwrap();
    let err = run_healthcheck(&addr.to_string())
        .await
        .expect_err("healthcheck should fail with 503 during shutdown drain");
    assert!(err.to_string().contains("503"));

    // Stopped server -> run_healthcheck returns Err.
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
    )
    .with_disk_logging_disabled();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    let handle = spawn_background_schedulers(coord, shutdown_rx, Duration::from_secs(5));
    tokio::task::yield_now().await;
    shutdown_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("background scheduler should exit promptly after shutdown signal")
        .expect("background scheduler task should not panic");
}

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

#[tokio::test]
async fn test_stalled_http_connection_exits_at_http_cap_and_runs_teardown_and_wal_checkpoint() {
    use axum::{routing::get, Router};
    use std::sync::atomic::AtomicBool;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("http_cap.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx.clone());

    let request_entered = Arc::new(Notify::new());
    let release_stall = Arc::new(Notify::new());
    let entered_c = Arc::clone(&request_entered);
    let release_c = Arc::clone(&release_stall);

    let app = Router::new().route(
        "/stall",
        get(move || {
            let entered = Arc::clone(&entered_c);
            let release = Arc::clone(&release_c);
            async move {
                entered.notify_one();
                release.notified().await;
                "done"
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (trigger_tx, trigger_rx) = tokio::sync::oneshot::channel::<()>();
    let (signal_fired_tx, signal_fired_rx) = tokio::sync::oneshot::channel::<()>();
    let shutdown_tx_sig = shutdown_tx.clone();
    let budgets = ShutdownBudgets {
        total: Duration::from_millis(6000),
        http_drain_cap: Duration::from_millis(150),
        log_flush_timeout: Duration::from_millis(500),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };

    let bg_completed = Arc::new(AtomicBool::new(false));
    let bg_completed_c = Arc::clone(&bg_completed);
    let mut bg_rx = shutdown_rx.clone();
    assert!(coord.spawn_background_task(async move {
        let _ = bg_rx.wait_for(|&v| v).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        bg_completed_c.store(true, Ordering::SeqCst);
    }));

    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx.clone(),
        budgets.background_drain_budget(),
    );
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));

    let server_fut = axum::serve(listener, app).with_graceful_shutdown(async move {
        let _ = trigger_rx.await;
        let _ = shutdown_tx_sig.send(true);
        let _ = signal_fired_tx.send(());
    });

    let _client_guard = AbortOnDrop(tokio::spawn(async move {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let _ = client.get(format!("http://{}/stall", addr)).send().await;
    }));

    let serve_task = tokio::spawn(serve_with_bounded_shutdown(
        server_fut,
        signal_fired_rx,
        budgets.http_drain_cap,
    ));

    tokio::time::timeout(Duration::from_secs(2), request_entered.notified())
        .await
        .expect("stalled HTTP request should enter handler");

    let shutdown_started_at = Instant::now();
    let _ = trigger_tx.send(());

    let drained_cleanly = tokio::time::timeout(Duration::from_secs(2), serve_task)
        .await
        .expect("bounded HTTP shutdown should return promptly at HTTP cap")
        .expect("serve task should not panic")
        .expect("serve_with_bounded_shutdown should succeed");
    let http_elapsed = shutdown_started_at.elapsed();

    assert!(
        !drained_cleanly,
        "stalled HTTP connection should hit the HTTP drain cap"
    );
    assert!(
        http_elapsed >= Duration::from_millis(100) && http_elapsed < Duration::from_secs(2),
        "expected HTTP drain to exit after 150ms cap without stalling, got {:?}",
        http_elapsed
    );

    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(shutdown_started_at),
        budgets,
    })
    .await;

    release_stall.notify_waiters();

    assert!(bg_completed.load(Ordering::SeqCst));
    assert!(report.scheduler_drained);
    assert!(report.webhooks_drained);
    assert!(report.background_tasks_drained);
    assert!(report.coord_drained);
    assert!(report.log_writer_drained);
    assert!(report.wal_checkpoint_ok);
}

#[tokio::test]
async fn test_parallel_background_drain_with_slow_scheduler_completes_within_budget() {
    use std::sync::atomic::AtomicBool;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("parallel_drain.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx.clone());

    // Background budget is 4800ms - (200ms + 4000ms) = 600ms.
    // Four tasks each taking 200ms would take 800ms sequentially (exceeding 600ms),
    // but complete in ~200ms when drained concurrently.
    let budgets = ShutdownBudgets {
        total: Duration::from_millis(4800),
        http_drain_cap: Duration::from_millis(100),
        log_flush_timeout: Duration::from_millis(200),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };

    let webhook_done = Arc::new(AtomicBool::new(false));
    let bg_done = Arc::new(AtomicBool::new(false));
    let job_done = Arc::new(AtomicBool::new(false));

    let scheduler_handle = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
    });

    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    {
        let webhook_done_c = Arc::clone(&webhook_done);
        webhook_tasks.lock().spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            webhook_done_c.store(true, Ordering::SeqCst);
        });
    }

    {
        let bg_done_c = Arc::clone(&bg_done);
        assert!(coord.spawn_background_task(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            bg_done_c.store(true, Ordering::SeqCst);
        }));
    }

    let job_guard = coord.begin_job(
        "task_sync",
        "drv-parallel",
        "Parallel Drain Job",
        "sync",
        "syncing",
    );
    let job_done_c = Arc::clone(&job_done);
    let _job_task = AbortOnDrop(tokio::spawn(async move {
        let _guard = job_guard;
        tokio::time::sleep(Duration::from_millis(200)).await;
        job_done_c.store(true, Ordering::SeqCst);
    }));

    shutdown_tx.send(true).unwrap();
    let started_at = Instant::now();
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(started_at),
        budgets,
    })
    .await;
    let elapsed = started_at.elapsed();

    assert!(webhook_done.load(Ordering::SeqCst));
    assert!(bg_done.load(Ordering::SeqCst));
    assert!(job_done.load(Ordering::SeqCst));
    assert!(report.scheduler_drained);
    assert!(report.webhooks_drained);
    assert!(report.background_tasks_drained);
    assert!(report.coord_drained);
    assert!(report.log_writer_drained);
    assert!(report.wal_checkpoint_ok);
    assert!(
        elapsed < Duration::from_millis(4500),
        "concurrent background drain + WAL checkpoint should finish within budget, took {:?}",
        elapsed
    );
}

#[tokio::test]
async fn test_checkpoint_wal_for_shutdown_respects_timeout_and_logs_warning() {
    use tracing_subscriber::layer::SubscriberExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wal_timeout.db")).unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let db_holder = db.clone();
    let holder = tokio::spawn(async move {
        let _ = db_holder
            .run_blocking_write(move |_wdb| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await;
    });

    tokio::time::timeout(Duration::from_secs(2), entered_rx)
        .await
        .expect("writer holder should acquire SQLite writer lock")
        .unwrap();

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(tracing_subscriber::fmt::layer().with_writer(buf.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    let started = Instant::now();
    let (ok, wal_res) = checkpoint_wal_for_shutdown(&db, Duration::from_millis(150)).await;
    let elapsed = started.elapsed();

    assert!(!ok, "WAL checkpoint should fail when writer lock stalls");
    assert!(wal_res.is_none());
    assert!(
        elapsed < Duration::from_secs(2),
        "WAL checkpoint timeout should bound wait, took {:?}",
        elapsed
    );
    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("SQLite WAL checkpoint failed during shutdown") && logs.contains("timed out"),
        "expected warning log on WAL checkpoint timeout, got: {}",
        logs
    );

    let _ = release_tx.send(());
    holder.await.unwrap();

    let (ok_after, wal_res_after) = checkpoint_wal_for_shutdown(&db, Duration::from_secs(2)).await;
    assert!(
        ok_after && matches!(wal_res_after, Some((0, _, _))),
        "WAL checkpoint should succeed once writer lock is released: {:?}",
        wal_res_after
    );
}

#[tokio::test]
async fn test_run_shutdown_teardown_stalled_scheduler_does_not_starve_downstream_drains() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("shutdown_budget.db");
    let db = Database::open(&db_path).unwrap();
    db.set_kv("shutdown_budget_marker", "written")
        .await
        .unwrap();

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx.clone());

    let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    // Simulate a stalled background scheduler task that never exits on its own.
    let scheduler_handle = tokio::spawn(async move {
        std::future::pending::<()>().await;
    });

    // Queue a webhook debouncer task that finishes promptly once shutdown is signalled.
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let events_wh = Arc::clone(&events);
    webhook_tasks.lock().spawn(async move {
        let _ = shutdown_rx.changed().await;
        events_wh.lock().push("webhook_drained");
    });

    // Register an active coordinator job that exits cooperatively on cancellation.
    let job_guard = coord.begin_job("task_sync", "t1", "Task 1", "sync", "running");
    let job_ctrl = job_guard.control();
    let events_job = Arc::clone(&events);
    let job_handle = tokio::spawn(async move {
        let _guard = job_guard;
        job_ctrl.cancelled().await;
        events_job.lock().push("coord_job_cancelled");
    });

    let budgets = ShutdownBudgets {
        total: Duration::from_millis(4500),
        http_drain_cap: Duration::from_millis(100),
        log_flush_timeout: Duration::from_millis(300),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };
    let started = Instant::now();
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord: coord.clone(),
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(started),
        budgets,
    })
    .await;
    let elapsed = started.elapsed();

    job_handle.await.unwrap();

    assert!(
        !report.scheduler_drained,
        "stalled scheduler must hit its bounded budget and be aborted"
    );
    assert!(
        report.webhooks_drained,
        "webhook tasks must still drain cleanly despite stalled scheduler"
    );
    assert!(
        report.coord_drained,
        "coordinator active jobs must still drain despite stalled scheduler"
    );
    assert!(
        report.log_writer_drained,
        "log writer must still flush within reserved finalization budget"
    );
    assert!(
        report.wal_checkpoint_ok && matches!(report.wal_checkpoint, Some((0, _, _))),
        "WAL checkpoint must succeed cleanly: {:?}",
        report.wal_checkpoint
    );
    assert!(
        elapsed < Duration::from_millis(4400),
        "shutdown teardown should complete quickly within bounded budgets, took {:?}",
        elapsed
    );

    let recorded = events.lock().clone();
    assert!(recorded.contains(&"webhook_drained"));
    assert!(recorded.contains(&"coord_job_cancelled"));
    assert!(!coord.has_active_work());
}

#[tokio::test]
async fn test_run_shutdown_teardown_flushes_logs_before_wal_checkpoint_truncates() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("shutdown_order.db");
    let db = Database::open(&db_path).unwrap();
    db.set_kv("shutdown_order_marker", "val").await.unwrap();

    let log_dir = tmp.path().join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![tmp.path().to_path_buf()])
    .with_shutdown_rx(shutdown_rx.clone());
    let mut log_cfg = coord.logging_config();
    log_cfg.log_dir = log_dir.to_string_lossy().to_string();
    coord.update_logging_config(log_cfg);
    coord.emit_log("INFO", "ShutdownTest", "buffered log before shutdown");

    let budgets = ShutdownBudgets {
        total: Duration::from_secs(6),
        http_drain_cap: Duration::from_millis(200),
        log_flush_timeout: Duration::from_millis(500),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };
    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx,
        budgets.background_drain_budget(),
    );
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));

    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(Instant::now()),
        budgets,
    })
    .await;

    assert!(report.scheduler_drained);
    assert!(report.webhooks_drained);
    assert!(report.background_tasks_drained);
    assert!(report.coord_drained);
    assert!(report.log_writer_drained);
    assert!(
        report.wal_checkpoint_ok && matches!(report.wal_checkpoint, Some((0, _, _))),
        "idle WAL checkpoint must report busy=0: {:?}",
        report.wal_checkpoint
    );

    let wal_path = db_path.with_extension("db-wal");
    if wal_path.exists() {
        assert_eq!(
            std::fs::metadata(&wal_path).unwrap().len(),
            0,
            "WAL file must be truncated to 0 bytes after shutdown checkpoint"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_shutdown_teardown_drains_and_closes_readers_before_wal_checkpoint() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("shutdown_reader_drain.db");
    let db = Database::open(&db_path).unwrap();
    db.set_kv("reader_drain_seed", "initial").await.unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let db_reader = db.clone();
    let active_reader = tokio::spawn(async move {
        db_reader
            .run_blocking(move |bdb| {
                let _ = bdb.get_kv("reader_drain_seed")?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(2), entered_rx)
        .await
        .expect("active reader should enter run_blocking")
        .unwrap();

    // Append WAL frames while the active reader is checked out.
    db.set_kv("reader_drain_pending", "wal_frame")
        .await
        .unwrap();
    assert!(
        db.wal_size_bytes() > 0,
        "WAL file should contain frames before shutdown checkpoint"
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx.clone());

    let budgets = ShutdownBudgets {
        total: Duration::from_secs(6),
        http_drain_cap: Duration::from_millis(200),
        log_flush_timeout: Duration::from_millis(300),
        wal_checkpoint_timeout: Duration::from_secs(3),
    };
    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx,
        budgets.background_drain_budget(),
    );
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));

    // Release the active reader shortly after shutdown teardown starts so it finishes
    // within the reader drain window before PRAGMA wal_checkpoint(TRUNCATE) runs.
    let releaser = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        let _ = release_tx.send(());
    });

    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db: db.clone(),
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(Instant::now()),
        budgets,
    })
    .await;

    releaser.await.unwrap();
    active_reader.await.unwrap().unwrap();

    assert_eq!(
        db.open_reader_connections(),
        0,
        "all ReaderPool connections must be closed before shutdown completes"
    );
    assert!(
        report.wal_checkpoint_ok && matches!(report.wal_checkpoint, Some((0, _, _))),
        "shutdown WAL checkpoint must complete with busy == 0: {:?}",
        report.wal_checkpoint
    );
    assert_eq!(
        db.wal_size_bytes(),
        0,
        "WAL file must truncate to 0 bytes after ReaderPool close and shutdown checkpoint"
    );
}

fn parse_prometheus_counter(snapshot: &str, metric_prefix: &str) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

#[tokio::test]
async fn test_join_set_reaping_and_draining_log_and_count_panics() {
    let metrics_handle =
        strmflow::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("joinset_panic.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();

    let sched_key = r#"strmflow_background_task_panics_total{pool="scheduled"}"#;
    let webhook_key = r#"strmflow_background_task_panics_total{pool="webhook"}"#;

    // Non-blocking try_join_next reaping catches panics, logs them, and increments counter.
    let before_sched = parse_prometheus_counter(&metrics_handle.render(), sched_key);
    let mut sched_tasks = tokio::task::JoinSet::new();
    let ok_done = Arc::new(Notify::new());
    let ok_done_c = Arc::clone(&ok_done);
    sched_tasks.spawn(async move {
        ok_done_c.notify_one();
    });
    sched_tasks.spawn(async {
        panic!("simulated scheduled reap panic");
    });
    ok_done.notified().await;

    let mut reaped_panics = 0usize;
    tokio::time::timeout(Duration::from_secs(2), async {
        while !sched_tasks.is_empty() {
            reaped_panics += strmflow::metrics::reap_join_set_finished(
                &mut sched_tasks,
                "scheduled",
                Some(&coord),
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("scheduled tasks should finish and be reaped");

    assert_eq!(reaped_panics, 1);
    let after_sched = parse_prometheus_counter(&metrics_handle.render(), sched_key);
    assert_eq!(after_sched, before_sched + 1);
    assert!(
        coord
            .log_ring
            .lock()
            .iter()
            .any(|e| e.level == "ERROR" && e.message.contains("simulated scheduled reap panic")),
        "reaped panic must be emitted to realtime log ring"
    );

    // drain_join_set catches panics, logs them, and increments counter.
    let before_webhook = parse_prometheus_counter(&metrics_handle.render(), webhook_key);
    let mut webhook_tasks = tokio::task::JoinSet::new();
    webhook_tasks.spawn(async {
        panic!("simulated webhook drain panic");
    });
    let drained = drain_join_set(
        &mut webhook_tasks,
        Duration::from_secs(2),
        "webhook",
        Some(&coord),
    )
    .await;
    assert!(drained);
    let after_webhook = parse_prometheus_counter(&metrics_handle.render(), webhook_key);
    assert_eq!(after_webhook, before_webhook + 1);
    assert!(
        coord
            .log_ring
            .lock()
            .iter()
            .any(|e| e.level == "ERROR" && e.message.contains("simulated webhook drain panic")),
        "drained panic must be emitted to realtime log ring"
    );

    // Aborted/cancelled tasks on drain timeout must NOT increment the panic counter.
    let mut stalled_tasks = tokio::task::JoinSet::new();
    stalled_tasks.spawn(async {
        std::future::pending::<()>().await;
    });
    let drained_stalled = drain_join_set(
        &mut stalled_tasks,
        Duration::from_millis(50),
        "webhook",
        Some(&coord),
    )
    .await;
    assert!(!drained_stalled);
    let after_abort = parse_prometheus_counter(&metrics_handle.render(), webhook_key);
    assert_eq!(
        after_abort, after_webhook,
        "aborted task must not be counted as a panic"
    );
}

#[tokio::test]
async fn test_shutdown_cancels_scheduled_and_fallback_incremental_polls_within_budget() {
    use chrono::Utc;
    use strmflow::models::{GoogleAccount, GoogleAuthType};

    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("shutdown_polls.db");
    let db = Database::open(&db_path).unwrap();

    let acc = GoogleAccount {
        id: "acc_sd_poll".into(),
        name: "ShutdownPollAcc".into(),
        email: "sdpoll@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let mut d_sched = sample_drive("", None);
    d_sched.drive_id = "drv_sched_sd".into();
    d_sched.account_id = acc.id.clone();
    d_sched.start_page_token = "tok_sched_1".into();
    db.upsert_drive(&d_sched).await.unwrap();

    let mut d_fallback = sample_drive("ch_fb", Some(Utc::now().timestamp_millis() + 3_600_000));
    d_fallback.drive_id = "drv_fallback_sd".into();
    d_fallback.account_id = acc.id.clone();
    d_fallback.start_page_token = "tok_fb_1".into();
    db.upsert_drive(&d_fallback).await.unwrap();

    let (changes_entered_tx, mut changes_entered_rx) = tokio::sync::watch::channel(0usize);
    let ce_srv = Arc::new(changes_entered_tx);
    let gd_app = axum::Router::new().route(
        "/drive/v3/changes",
        axum::routing::get(move || {
            let ce = Arc::clone(&ce_srv);
            async move {
                ce.send_modify(|n| *n += 1);
                tokio::time::sleep(Duration::from_secs(10)).await;
                axum::Json(serde_json::json!({
                    "newStartPageToken": "tok_should_not_advance",
                    "changes": []
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, gd_app).await;
    }));

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 50.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx.clone());
    coord
        .gdrive
        .auth()
        .seed_access_token(&acc.id, "mock_sd_tok");

    let budgets = ShutdownBudgets {
        total: Duration::from_millis(5500),
        http_drain_cap: Duration::from_millis(200),
        log_flush_timeout: Duration::from_millis(300),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };
    let bg_budget = budgets.background_drain_budget();

    let coord_sched = coord.clone();
    let scheduler_handle = tokio::spawn(async move {
        let mut scheduled_tasks = tokio::task::JoinSet::new();
        for (did, source) in [
            ("drv_sched_sd", "ScheduledIncremental"),
            ("drv_fallback_sd", "WebhookFallbackPoll"),
        ] {
            let c = coord_sched.clone();
            scheduled_tasks.spawn(async move {
                let shutdown_ctrl = c.shutdown_linked_control();
                let _ = c
                    .run_drive_incremental_sync_with_control(
                        did,
                        source,
                        false,
                        Some(shutdown_ctrl.control()),
                    )
                    .await;
            });
        }
        strmflow::engine::wait_for_shutdown(&mut shutdown_rx).await;
        let _ = drain_join_set(
            &mut scheduled_tasks,
            bg_budget,
            "scheduled",
            Some(&coord_sched),
        )
        .await;
    });

    tokio::time::timeout(Duration::from_secs(3), async {
        changes_entered_rx
            .wait_for(|&n| n >= 2)
            .await
            .expect("changes_entered watch channel should stay open");
    })
    .await
    .expect("both ScheduledIncremental and WebhookFallbackPoll should reach /changes");

    assert!(
        coord.list_active_jobs().is_empty(),
        "silent ScheduledIncremental and WebhookFallbackPoll runs must not appear in /api/jobs/active"
    );

    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let started = Instant::now();
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord: coord.clone(),
        db: db.clone(),
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(started),
        budgets,
    })
    .await;
    let elapsed = started.elapsed();

    assert!(
        report.scheduler_drained,
        "shutdown must cancel ScheduledIncremental and WebhookFallbackPoll inside bg_budget"
    );
    assert!(report.background_tasks_drained);
    assert!(report.coord_drained);
    assert!(report.wal_checkpoint_ok);
    assert!(
        elapsed < Duration::from_millis(5000),
        "shutdown teardown should complete promptly once polls observe cancellation, took {:?}",
        elapsed
    );
    // ReaderPool is intentionally closed during shutdown teardown before WAL checkpointing;
    // reopen the database file to verify persisted tokens did not advance.
    let reopened = Database::open(&db_path).unwrap();
    assert_eq!(
        reopened
            .get_drive("drv_sched_sd")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_sched_1"
    );
    assert_eq!(
        reopened
            .get_drive("drv_fallback_sd")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_fb_1"
    );
}

#[tokio::test]
async fn test_sqlite_maintenance_scheduler_checkpoints_wal_and_prunes_self_uploads() {
    let now = Instant::now();
    let threshold = 32 * 1024 * 1024;
    let interval = Duration::from_secs(1800);

    assert!(!should_run_wal_maintenance(
        1024,
        Some(now),
        now + Duration::from_secs(60),
        threshold,
        interval,
    ));
    assert!(should_run_wal_maintenance(
        threshold,
        Some(now),
        now + Duration::from_secs(15),
        threshold,
        interval,
    ));
    assert!(should_run_wal_maintenance(
        0,
        Some(now),
        now + interval,
        threshold,
        interval,
    ));

    let prune_interval = Duration::from_secs(3600);
    assert!(should_run_self_uploads_prune(None, now, prune_interval));
    assert!(!should_run_self_uploads_prune(
        Some(now),
        now + Duration::from_secs(60),
        prune_interval,
    ));
    assert!(should_run_self_uploads_prune(
        Some(now),
        now + prune_interval,
        prune_interval,
    ));

    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("sched_maintenance.db");
    let db = Database::open(&db_path).unwrap();
    db.set_kv("wal_seed_key", "wal_seed_payload").await.unwrap();
    assert!(db.wal_size_bytes() > 0);

    db.record_self_upload("fresh_sched", "md5_fresh")
        .await
        .unwrap();
    let now_ts = chrono::Utc::now().timestamp();
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "INSERT INTO self_uploads (file_id, md5_checksum, uploaded_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "expired_sched",
                "md5_exp",
                now_ts - DEFAULT_SELF_UPLOAD_TTL_SECS - 60
            ],
        )
        .unwrap();
    }

    let in_flight = InFlightJobTracker::default();
    let mut scheduled_tasks = tokio::task::JoinSet::new();
    let mut maintenance_state = SqliteMaintenanceState {
        last_wal_checkpoint: Some(now),
        last_self_uploads_prune: None,
    };
    let default_cfg = SqliteMaintenanceConfig {
        wal_threshold_bytes: threshold,
        wal_interval: interval,
        wal_timeout: Duration::from_secs(2),
        self_uploads_prune_interval: prune_interval,
        self_uploads_ttl_secs: DEFAULT_SELF_UPLOAD_TTL_SECS,
    };

    // Initial tick below WAL threshold prunes expired self_uploads without checkpointing WAL.
    schedule_sqlite_maintenance(
        &db,
        &in_flight,
        &mut scheduled_tasks,
        now,
        &mut maintenance_state,
        &default_cfg,
    );

    assert_eq!(scheduled_tasks.len(), 1);
    assert_eq!(maintenance_state.last_self_uploads_prune, Some(now));
    while scheduled_tasks.join_next().await.is_some() {}

    assert!(!db.is_self_upload("expired_sched", "md5_exp").await.unwrap());
    assert!(db.is_self_upload("fresh_sched", "md5_fresh").await.unwrap());
    assert!(db.wal_size_bytes() > 0);

    // Tick meeting WAL threshold spawns WAL checkpoint and truncates WAL to 0 bytes.
    let wal_tick = now + Duration::from_secs(15);
    let low_threshold_cfg = SqliteMaintenanceConfig {
        wal_threshold_bytes: 1,
        ..default_cfg
    };
    schedule_sqlite_maintenance(
        &db,
        &in_flight,
        &mut scheduled_tasks,
        wal_tick,
        &mut maintenance_state,
        &low_threshold_cfg,
    );

    assert_eq!(scheduled_tasks.len(), 1);
    assert_eq!(maintenance_state.last_wal_checkpoint, Some(wal_tick));
    while scheduled_tasks.join_next().await.is_some() {}

    assert_eq!(
        db.wal_size_bytes(),
        0,
        "scheduled maintenance must truncate WAL when threshold is reached"
    );

    // Immediate subsequent tick below threshold and before interval must spawn nothing.
    schedule_sqlite_maintenance(
        &db,
        &in_flight,
        &mut scheduled_tasks,
        wal_tick + Duration::from_secs(15),
        &mut maintenance_state,
        &default_cfg,
    );
    assert!(scheduled_tasks.is_empty());
}

#[test]
fn test_compute_runtime_teardown_grace_bounds_within_window() {
    let base = std::time::Instant::now();
    let drain_timeout = Duration::from_secs(25);
    let buffer = Duration::from_secs(2);

    // Remaining drain budget plus buffer when teardown finishes early.
    assert_eq!(
        compute_runtime_teardown_grace(
            Some(base),
            base + Duration::from_secs(20),
            drain_timeout,
            buffer
        ),
        Duration::from_secs(7)
    );

    // Within the buffer window after drain_timeout elapsed.
    assert_eq!(
        compute_runtime_teardown_grace(
            Some(base),
            base + Duration::from_secs(26),
            drain_timeout,
            buffer
        ),
        Duration::from_secs(1)
    );

    // Saturates at zero once drain_timeout + buffer has been exhausted.
    assert_eq!(
        compute_runtime_teardown_grace(
            Some(base),
            base + Duration::from_secs(30),
            drain_timeout,
            buffer
        ),
        Duration::ZERO
    );

    // Falls back to buffer when no shutdown signal timestamp was recorded.
    assert_eq!(
        compute_runtime_teardown_grace(None, base, drain_timeout, buffer),
        buffer
    );

    // Saturates cleanly when now precedes shutdown_started_at or budgets are zero.
    assert_eq!(
        compute_runtime_teardown_grace(
            Some(base + Duration::from_secs(5)),
            base,
            drain_timeout,
            buffer
        ),
        drain_timeout + buffer
    );
    assert_eq!(
        compute_runtime_teardown_grace(Some(base), base, Duration::ZERO, Duration::ZERO),
        Duration::ZERO
    );
}

#[test]
fn test_shutdown_runtime_bounded_exits_within_grace_with_stalled_spawn_blocking() {
    use tracing_subscriber::layer::SubscriberExt;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    rt.block_on(async {
        tokio::task::spawn_blocking(move || {
            let _ = entered_tx.send(());
            loop {
                std::thread::park();
            }
        });
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("stalled spawn_blocking task should start");
    });

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let report = ShutdownTeardownReport {
        scheduler_drained: true,
        webhooks_drained: true,
        background_tasks_drained: true,
        coord_drained: false,
        notify_drained: true,
        log_writer_drained: true,
        wal_checkpoint_ok: false,
        wal_checkpoint: None,
    };

    let grace = Duration::from_millis(150);
    let started = std::time::Instant::now();
    let clean = shutdown_runtime_bounded(rt, grace, Some(report));
    let elapsed = started.elapsed();

    assert!(
        !clean,
        "shutdown_runtime_bounded must report false when stalled blocking task hits grace cap"
    );
    assert!(
        elapsed >= grace.saturating_sub(Duration::from_millis(25))
            && elapsed < Duration::from_secs(2),
        "runtime teardown must complete within bounded grace window, took {:?}",
        elapsed
    );

    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.contains("Tokio runtime teardown reached grace cap")
            && logs.contains("component=\"runtime\"")
            && logs.contains("wal_checkpoint_ok=false"),
        "expected structured runtime teardown warning, got: {}",
        logs
    );
}

#[test]
fn test_shutdown_runtime_bounded_completes_cleanly_without_stalled_tasks() {
    use tracing_subscriber::layer::SubscriberExt;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        tokio::task::spawn_blocking(|| 42).await.unwrap();
    });

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(tracing_subscriber::fmt::layer().with_writer(buf.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    let started = std::time::Instant::now();
    let clean = shutdown_runtime_bounded(rt, Duration::from_secs(2), None);
    let elapsed = started.elapsed();

    assert!(clean, "clean runtime teardown should report true");
    assert!(
        elapsed < Duration::from_secs(2),
        "clean runtime teardown should finish promptly, took {:?}",
        elapsed
    );
    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        logs.trim().is_empty(),
        "clean runtime teardown should not emit warnings, got: {}",
        logs
    );
}

/// Parses `CliArgs` from explicit argv without reading process environment variables,
/// keeping multi-threaded unit tests completely free of `std::env::set_var` / `remove_var`.
fn parse_cli_args_without_env<I, T>(argv: I) -> Result<CliArgs, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    use clap::{builder::Resettable, CommandFactory, FromArgMatches};

    let cmd = CliArgs::command().mut_args(|arg| arg.env(Resettable::Reset));
    let matches = cmd.try_get_matches_from(argv)?;
    CliArgs::from_arg_matches(&matches)
}

#[test]
fn test_cli_args_command_env_bindings_and_delimiters() {
    use clap::CommandFactory;
    use std::ffi::OsStr;

    let cmd = CliArgs::command();
    cmd.clone().debug_assert();

    let expected_envs = [
        ("listen", Some("STRMFLOW_LISTEN")),
        ("data_dir", Some("STRMFLOW_DATA_DIR")),
        ("log_level", Some("STRMFLOW_LOG_LEVEL")),
        ("log_format", Some("STRMFLOW_LOG_FORMAT")),
        ("healthcheck", None),
        ("metrics_enabled", Some("STRMFLOW_METRICS_ENABLED")),
        ("metrics_token", Some("STRMFLOW_METRICS_TOKEN")),
        (
            "metrics_loopback_only",
            Some("STRMFLOW_METRICS_LOOPBACK_ONLY"),
        ),
        ("allowed_local_roots", Some("STRMFLOW_ALLOWED_LOCAL_ROOTS")),
        ("docker_self_update", None),
        ("container_id", None),
        ("image", None),
    ];

    for (arg_id, expected_env) in expected_envs {
        let arg = cmd
            .get_arguments()
            .find(|a| a.get_id() == arg_id)
            .unwrap_or_else(|| panic!("missing CLI arg definition: {}", arg_id));
        assert_eq!(
            arg.get_env(),
            expected_env.map(OsStr::new),
            "unexpected env binding for CLI arg {}",
            arg_id
        );
    }

    for hidden_id in ["docker_self_update", "container_id", "image"] {
        let arg = cmd
            .get_arguments()
            .find(|a| a.get_id() == hidden_id)
            .unwrap_or_else(|| panic!("missing hidden CLI arg definition: {}", hidden_id));
        assert!(
            arg.is_hide_set(),
            "internal arg {} must stay hidden",
            hidden_id
        );
    }

    let allowed_roots_arg = cmd
        .get_arguments()
        .find(|a| a.get_id() == "allowed_local_roots")
        .expect("allowed_local_roots arg must exist");
    assert_eq!(allowed_roots_arg.get_value_delimiter(), Some(','));
}

#[test]
fn test_cli_args_defaults() {
    let args = parse_cli_args_without_env(["strmflow"]).expect("parse default CLI args");

    assert_eq!(args.listen, "127.0.0.1:8686");
    assert_eq!(args.data_dir, PathBuf::from("./data"));
    assert_eq!(args.log_level, None);
    assert_eq!(args.log_format, strmflow::logging::LogFormat::Text);
    assert!(!args.healthcheck);
    assert_eq!(args.metrics_enabled, None);
    assert_eq!(args.metrics_token, None);
    assert_eq!(args.metrics_loopback_only, None);
    assert!(args.allowed_local_roots.is_empty());
}

#[test]
fn test_cli_args_flags_parse_all_security_options() {
    let args = parse_cli_args_without_env([
        "strmflow",
        "--listen",
        "0.0.0.0:9090",
        "--data-dir",
        "/var/lib/strmflow",
        "--log-level",
        "debug",
        "--log-format",
        "json",
        "--healthcheck",
        "--metrics-enabled",
        "true",
        "--metrics-token",
        "cli-metrics-secret",
        "--metrics-loopback-only",
        "false",
        "--allowed-local-roots",
        "/srv/media,/mnt/nas",
    ])
    .expect("parse explicit CLI flags");

    assert_eq!(args.listen, "0.0.0.0:9090");
    assert_eq!(args.data_dir, PathBuf::from("/var/lib/strmflow"));
    assert_eq!(args.log_level.as_deref(), Some("debug"));
    assert_eq!(args.log_format, strmflow::logging::LogFormat::Json);
    assert!(args.healthcheck);
    assert_eq!(args.metrics_enabled, Some(true));
    assert_eq!(args.metrics_token.as_deref(), Some("cli-metrics-secret"));
    assert_eq!(args.metrics_loopback_only, Some(false));
    assert_eq!(
        args.allowed_local_roots,
        vec![PathBuf::from("/srv/media"), PathBuf::from("/mnt/nas")]
    );

    let toggled = parse_cli_args_without_env([
        "strmflow",
        "--metrics-enabled=false",
        "--metrics-loopback-only=true",
    ])
    .expect("parse toggled boolean CLI flags");
    assert_eq!(toggled.metrics_enabled, Some(false));
    assert_eq!(toggled.metrics_loopback_only, Some(true));
}

#[test]
fn test_cli_args_rejects_invalid_boolean_flags() {
    assert!(
        parse_cli_args_without_env(["strmflow", "--metrics-enabled", "maybe"]).is_err(),
        "invalid --metrics-enabled value must be rejected"
    );
    assert!(
        parse_cli_args_without_env(["strmflow", "--metrics-loopback-only", "yesno"]).is_err(),
        "invalid --metrics-loopback-only value must be rejected"
    );
}

#[test]
fn test_cli_args_validate_boundaries_and_conflicts() {
    use strmflow::cli::{MAX_ALLOWED_LOCAL_ROOTS, MAX_CLI_STRING_LEN};

    // Conflicting operational modes must be rejected.
    let conflict =
        parse_cli_args_without_env(["strmflow", "--healthcheck", "--docker-self-update"]).unwrap();
    assert!(conflict
        .validate()
        .unwrap_err()
        .to_string()
        .contains("cannot be used together"));

    // Healthcheck requires a concrete non-zero port.
    for zero_port in ["127.0.0.1:0", "[::]:0"] {
        let hc_zero =
            parse_cli_args_without_env(["strmflow", "--healthcheck", "--listen", zero_port])
                .unwrap();
        assert!(hc_zero
            .validate()
            .unwrap_err()
            .to_string()
            .contains("non-zero listen port"));
    }

    // Invalid listen syntax fails validation in server and healthcheck modes.
    for bad_listen in ["localhost:8686", "127.0.0.1:70000", "::1:8686"] {
        let bad = parse_cli_args_without_env(["strmflow", "--listen", bad_listen]).unwrap();
        assert!(bad
            .validate()
            .unwrap_err()
            .to_string()
            .contains("invalid --listen"));
    }

    // Exact MAX_ALLOWED_LOCAL_ROOTS count succeeds; +1 fails.
    let exact_roots = (0..MAX_ALLOWED_LOCAL_ROOTS)
        .map(|i| format!("/srv/root-{i}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        parse_cli_args_without_env(["strmflow", "--allowed-local-roots", &exact_roots])
            .unwrap()
            .validate()
            .is_ok()
    );
    let overflow_roots = format!("{exact_roots},/srv/root-extra");
    assert!(
        parse_cli_args_without_env(["strmflow", "--allowed-local-roots", &overflow_roots])
            .unwrap()
            .validate()
            .is_err()
    );

    // Exact MAX_CLI_STRING_LEN succeeds; +1 fails for --log-level and --metrics-token.
    let max_str = "a".repeat(MAX_CLI_STRING_LEN);
    let over_str = "a".repeat(MAX_CLI_STRING_LEN + 1);
    assert!(
        parse_cli_args_without_env(["strmflow", "--log-level", &max_str])
            .unwrap()
            .validate()
            .is_ok()
    );
    assert!(
        parse_cli_args_without_env(["strmflow", "--log-level", &over_str])
            .unwrap()
            .validate()
            .is_err()
    );
    assert!(
        parse_cli_args_without_env(["strmflow", "--metrics-token", &max_str])
            .unwrap()
            .validate()
            .is_ok()
    );
    assert!(
        parse_cli_args_without_env(["strmflow", "--metrics-token", &over_str])
            .unwrap()
            .validate()
            .is_err()
    );

    // Blank data-dir and NUL bytes fail validation.
    assert!(
        parse_cli_args_without_env(["strmflow", "--data-dir", "   "])
            .unwrap()
            .validate()
            .is_err()
    );
    let mut nul_token = parse_cli_args_without_env(["strmflow"]).unwrap();
    nul_token.metrics_token = Some("abc\0def".to_string());
    assert!(nul_token.validate().is_err());
}

#[tokio::test]
async fn test_run_shutdown_teardown_flushes_emby_batches_and_drains_notify_queue() {
    use axum::{http::StatusCode, routing::post, Router};

    let received = Arc::new(Mutex::new(Vec::<String>::new()));
    let received_srv = Arc::clone(&received);
    let app = Router::new().route(
        "/notify",
        post(move |body: String| {
            let store = Arc::clone(&received_srv);
            async move {
                store.lock().push(body);
                StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("notify_teardown.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx.clone());
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        dispatcher,
    )
    .with_shutdown_rx(shutdown_rx.clone());

    let mut cfg = strmflow::models::AppConfig::default();
    cfg.telegram.emby_aggregate_window_secs = 30;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MockNotify".to_string();
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".to_string();
    cfg.custom_notify.body_template =
        r#"{"title":"{{title}}","content":"{{content}}"}"#.to_string();

    let card = strmflow::integrations::EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        title: "Shutdown Show".to_string(),
        series_id: "series-sd-1".to_string(),
        season_number: Some(1),
        episode_numbers: vec![3],
        ..Default::default()
    };
    coord.dispatcher.enqueue_emby_media_notification(
        cfg.clone(),
        coord.dispatcher.lan_client.clone(),
        card,
    );
    coord.dispatcher.enqueue_notification(
        cfg,
        coord.dispatcher.lan_client.clone(),
        "sync_task".to_string(),
        "Sync Finished".to_string(),
        "All files synced".to_string(),
    );

    let budgets = ShutdownBudgets {
        total: Duration::from_secs(4),
        http_drain_cap: Duration::from_millis(200),
        log_flush_timeout: Duration::from_millis(400),
        wal_checkpoint_timeout: Duration::from_millis(1200),
    };
    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx,
        budgets.background_drain_budget(),
    );
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));

    let started = Instant::now();
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: Some(started),
        budgets,
    })
    .await;

    assert!(report.scheduler_drained);
    assert!(report.webhooks_drained);
    assert!(report.background_tasks_drained);
    assert!(report.coord_drained);
    assert!(report.notify_drained);
    assert!(report.log_writer_drained);
    assert!(report.wal_checkpoint_ok);

    let payloads = received.lock().clone();
    assert_eq!(
        payloads.len(),
        2,
        "expected both generic notification and flushed Emby batch to be delivered: {:?}",
        payloads
    );
    assert!(payloads.iter().any(|p| p.contains("Shutdown Show")));
    assert!(payloads.iter().any(|p| p.contains("S01 E03")));
    assert!(payloads.iter().any(|p| p.contains("Sync Finished")));
}

#[tokio::test]
async fn test_run_shutdown_teardown_records_panicking_scheduler_join() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("shutdown_scheduler_panic.db");
    let db = Database::open(&db_path).unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled()
    .with_shutdown_rx(shutdown_rx);

    let scheduler_handle = tokio::spawn(async move {
        panic!("scheduler panic test");
    });

    let budgets = ShutdownBudgets {
        total: Duration::from_millis(4500),
        http_drain_cap: Duration::from_millis(100),
        log_flush_timeout: Duration::from_millis(300),
        wal_checkpoint_timeout: Duration::from_millis(4000),
    };
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord: coord.clone(),
        db,
        scheduler_handle,
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        shutdown_started_at: Some(Instant::now()),
        budgets,
    })
    .await;

    assert!(report.scheduler_drained);
    let logs = coord.get_buffered_logs();
    assert!(
        logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "BackgroundTask"
                && ev.message.contains("'scheduler'")
                && ev.message.contains("scheduler panic test")
        }),
        "expected BackgroundTask panic log for scheduler pool, got: {:?}",
        logs
    );
}
