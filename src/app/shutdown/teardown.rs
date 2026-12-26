use super::budgets::{clamp_timer_budget, ShutdownTeardownContext, ShutdownTeardownReport};
use std::time::Duration;
use strmflow::db::Database;
use tokio::time::Instant;

pub(crate) async fn checkpoint_wal_for_shutdown(
    db: &Database,
    timeout: Duration,
) -> (bool, Option<(i64, i64, i64)>) {
    // Serialize shutdown WAL checkpoint tests so sibling NoSubscriber tests cannot
    // lazily register warning callsites with Interest::never() mid-test.
    #[cfg(test)]
    let _wal_test_guard = {
        static WAL_CHECKPOINT_TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
            std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));
        let guard = WAL_CHECKPOINT_TEST_LOCK.lock().await;
        tracing::callsite::rebuild_interest_cache();
        guard
    };
    let timeout = clamp_timer_budget(timeout);
    let deadline = Instant::now().checked_add(timeout);
    let reader_drain_budget = timeout / 2;
    let readers_drained = db.drain_and_close_readers(reader_drain_budget).await;
    if !readers_drained {
        tracing::warn!(
            "Timed out draining active SQLite readers after {:?}; proceeding with shutdown WAL checkpoint",
            reader_drain_budget
        );
    }

    let checkpoint_budget =
        deadline.map_or(timeout, |d| d.saturating_duration_since(Instant::now()));
    match db.checkpoint_wal_with_timeout(checkpoint_budget).await {
        Ok((busy, log_frames, checkpointed_frames)) => {
            if busy != 0 {
                tracing::warn!(
                    "SQLite WAL checkpoint completed with busy={} (log_frames={}, checkpointed_frames={}); WAL may not be fully truncated",
                    busy,
                    log_frames,
                    checkpointed_frames
                );
                (false, Some((busy, log_frames, checkpointed_frames)))
            } else {
                tracing::info!(
                    "SQLite WAL checkpoint complete (busy={}, log_frames={}, checkpointed_frames={})",
                    busy,
                    log_frames,
                    checkpointed_frames
                );
                (true, Some((busy, log_frames, checkpointed_frames)))
            }
        }
        Err(err) => {
            tracing::warn!("SQLite WAL checkpoint failed during shutdown: {}", err);
            (false, None)
        }
    }
}

pub(crate) async fn run_shutdown_teardown(ctx: ShutdownTeardownContext) -> ShutdownTeardownReport {
    // Ensure shutdown is broadcast and active jobs are cancelled even if the HTTP server exited without a signal.
    let _ = ctx.shutdown_tx.send(true);
    let _ = ctx.coord.cancel_all_active_jobs();
    let started_at = ctx.shutdown_started_at.unwrap_or_else(Instant::now);
    let total_budget = clamp_timer_budget(ctx.budgets.total);
    let drain_deadline = started_at.checked_add(total_budget);
    let bg_deadline = drain_deadline.map(|d| {
        d.checked_sub(ctx.budgets.finalization_reserve())
            .unwrap_or(started_at)
    });
    let bg_budget = clamp_timer_budget(bg_deadline.map_or_else(
        || ctx.budgets.background_drain_budget(),
        |d| d.saturating_duration_since(Instant::now()),
    ));

    let mut scheduler_handle = ctx.scheduler_handle;
    let mut pending_webhook_tasks = std::mem::take(&mut *ctx.webhook_tasks.lock());

    let scheduler_fut = async {
        if let Ok(res) = tokio::time::timeout(bg_budget, &mut scheduler_handle).await {
            strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
            true
        } else {
            tracing::warn!("Timed out waiting for background scheduler task; aborting");
            scheduler_handle.abort();
            let res = scheduler_handle.await;
            strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
            false
        }
    };
    let webhook_fut = strmflow::metrics::drain_join_set(
        &mut pending_webhook_tasks,
        bg_budget,
        "webhook",
        Some(&ctx.coord),
    );
    let bg_tasks_fut = ctx.coord.drain_background_tasks(bg_budget);
    let coord_drain_fut = async {
        let ok = ctx.coord.shutdown_drain(bg_budget).await;
        if !ok {
            tracing::warn!(
                "Shutdown drain timeout reached while some jobs/workflows were still active"
            );
        }
        ok
    };

    // Drain scheduler, webhooks, tracked background tasks, and active jobs concurrently.
    let (scheduler_drained, webhooks_drained, background_tasks_drained, coord_drained) =
        tokio::join!(scheduler_fut, webhook_fut, bg_tasks_fut, coord_drain_fut);

    // Flush buffered Emby batches, close the notification queue, and drain queued deliveries
    // within the remaining pre-finalization budget before flushing logs and checkpointing WAL.
    let notify_budget = clamp_timer_budget(bg_deadline.map_or_else(
        || ctx.budgets.background_drain_budget(),
        |d| d.saturating_duration_since(Instant::now()),
    ));
    let notify_drained = ctx.coord.dispatcher.shutdown_drain(notify_budget).await;

    // Reserve finalization budget for buffered log writer and SQLite WAL checkpoint.
    let remaining = || {
        clamp_timer_budget(drain_deadline.map_or(total_budget, |d| {
            d.saturating_duration_since(Instant::now())
        }))
    };
    let log_budget = clamp_timer_budget(ctx.budgets.log_flush_timeout).min(remaining());
    let log_writer_drained = ctx.coord.shutdown_log_writer_with_timeout(log_budget).await;

    let wal_budget = clamp_timer_budget(ctx.budgets.wal_checkpoint_timeout).min(remaining());
    let (wal_checkpoint_ok, wal_checkpoint) =
        checkpoint_wal_for_shutdown(&ctx.db, wal_budget).await;

    ShutdownTeardownReport {
        scheduler_drained,
        webhooks_drained,
        background_tasks_drained,
        coord_drained,
        notify_drained,
        log_writer_drained,
        wal_checkpoint_ok,
        wal_checkpoint,
    }
}

#[cfg(test)]
mod tests {
    use super::super::budgets::{ShutdownBudgets, ShutdownTeardownContext};
    use super::{checkpoint_wal_for_shutdown, run_shutdown_teardown};
    use parking_lot::Mutex;
    use std::sync::Arc;
    use std::time::Duration;
    use strmflow::db::Database;
    use strmflow::engine::SyncCoordinator;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;
    use tokio::time::Instant;

    fn make_test_coord(
        db: Database,
        shutdown_rx: tokio::sync::watch::Receiver<bool>,
    ) -> SyncCoordinator {
        SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled()
        .with_shutdown_rx(shutdown_rx)
    }

    #[tokio::test]
    async fn run_shutdown_teardown_without_started_at_broadcasts_shutdown_and_drains() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_none_start.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx.clone());

        let mut sched_rx = shutdown_rx.clone();
        let scheduler_handle = tokio::spawn(async move {
            let _ = sched_rx.wait_for(|&v| v).await;
        });

        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            shutdown_started_at: None,
            budgets: ShutdownBudgets {
                total: Duration::from_secs(4),
                http_drain_cap: Duration::from_millis(100),
                log_flush_timeout: Duration::from_millis(300),
                wal_checkpoint_timeout: Duration::from_secs(2),
            },
        })
        .await;

        assert!(*shutdown_rx.borrow());
        assert!(report.scheduler_drained);
        assert!(report.webhooks_drained);
        assert!(report.background_tasks_drained);
        assert!(report.coord_drained);
        assert!(report.notify_drained);
        assert!(report.log_writer_drained);
        assert!(report.wal_checkpoint_ok);
    }

    #[tokio::test]
    async fn run_shutdown_teardown_with_zero_total_budget_aborts_stalled_subsystems() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_zero_budget.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx);

        let scheduler_handle = tokio::spawn(async {
            std::future::pending::<()>().await;
        });
        let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
        webhook_tasks.lock().spawn(async {
            std::future::pending::<()>().await;
        });
        let _active_job = coord.begin_job("task_sync", "d1", "Stalled Job", "sync", "running");

        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks,
            shutdown_started_at: Some(Instant::now()),
            budgets: ShutdownBudgets {
                total: Duration::ZERO,
                http_drain_cap: Duration::ZERO,
                log_flush_timeout: Duration::from_secs(2),
                wal_checkpoint_timeout: Duration::from_secs(2),
            },
        })
        .await;

        assert!(!report.scheduler_drained);
        assert!(!report.webhooks_drained);
        assert!(!report.coord_drained);
    }

    #[tokio::test]
    async fn run_shutdown_teardown_handles_oversubscribed_reserve_and_expired_deadline() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_oversubscribed.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx);

        let scheduler_handle = tokio::spawn(async {
            std::future::pending::<()>().await;
        });

        // Reserve (3s + 3s) exceeds total (2s), and started_at is already 5s in the past.
        let started_in_past = Instant::now()
            .checked_sub(Duration::from_secs(5))
            .unwrap_or_else(Instant::now);
        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            shutdown_started_at: Some(started_in_past),
            budgets: ShutdownBudgets {
                total: Duration::from_secs(2),
                http_drain_cap: Duration::from_millis(100),
                log_flush_timeout: Duration::from_secs(3),
                wal_checkpoint_timeout: Duration::from_secs(3),
            },
        })
        .await;

        assert!(!report.scheduler_drained);
        assert!(report.webhooks_drained);
        assert!(report.background_tasks_drained);
        assert!(report.coord_drained);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn checkpoint_wal_for_shutdown_warns_when_active_reader_exceeds_drain_budget() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("wal_reader_timeout.db")).unwrap();
        db.set_kv("seed_k", "seed_v").await.unwrap();

        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let db_reader = db.clone();
        let reader_handle = tokio::spawn(async move {
            let _ = db_reader
                .run_blocking(move |bdb| {
                    let _ = bdb.get_kv("seed_k")?;
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                    Ok(())
                })
                .await;
        });

        tokio::time::timeout(Duration::from_secs(2), entered_rx)
            .await
            .expect("reader should enter run_blocking")
            .unwrap();

        // Reader holds a read connection past timeout / 2; checkpoint still proceeds cleanly.
        let (_ok, _stats) = checkpoint_wal_for_shutdown(&db, Duration::from_millis(40)).await;

        let _ = release_tx.send(());
        reader_handle.await.unwrap();
    }

    #[tokio::test]
    async fn run_shutdown_teardown_handles_duration_max_budget_and_panicking_scheduler() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_max_budget.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx);

        let scheduler_handle = tokio::spawn(async {
            panic!("simulated scheduler panic during shutdown");
        });

        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            shutdown_started_at: Some(Instant::now()),
            budgets: ShutdownBudgets {
                total: Duration::MAX,
                http_drain_cap: Duration::from_secs(1),
                log_flush_timeout: Duration::from_secs(1),
                wal_checkpoint_timeout: Duration::from_secs(2),
            },
        })
        .await;

        // Panicking scheduler is reaped within budget without crashing teardown.
        assert!(report.scheduler_drained);
        assert!(report.webhooks_drained);
        assert!(report.background_tasks_drained);
        assert!(report.coord_drained);
        assert!(report.notify_drained);
        assert!(report.log_writer_drained);
        assert!(report.wal_checkpoint_ok);
    }

    #[tokio::test]
    async fn run_shutdown_teardown_cancels_active_jobs_and_drains_with_max_total_budget() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_cancel_jobs.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx.clone());

        let job_guard = coord.begin_job("task_sync", "d1", "Active Job", "sync", "running");
        let job_ctrl = job_guard.control();
        assert!(!job_ctrl.is_cancelled());

        let job_ctrl_c = Arc::clone(&job_ctrl);
        let job_task = tokio::spawn(async move {
            let _guard = job_guard;
            job_ctrl_c.cancelled().await;
        });

        let mut sched_rx = shutdown_rx.clone();
        let scheduler_handle = tokio::spawn(async move {
            let _ = sched_rx.wait_for(|&v| v).await;
        });

        // Finite finalization reserves keep bg_budget > 0 even when total/http_drain_cap are Duration::MAX.
        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            shutdown_started_at: None,
            budgets: ShutdownBudgets {
                total: Duration::MAX,
                http_drain_cap: Duration::MAX,
                log_flush_timeout: Duration::from_secs(1),
                wal_checkpoint_timeout: Duration::from_secs(2),
            },
        })
        .await;

        job_task.await.expect("active job should exit on cancel");
        assert!(job_ctrl.is_cancelled());
        assert!(report.scheduler_drained);
        assert!(report.coord_drained);
        assert!(report.log_writer_drained);
        assert!(report.wal_checkpoint_ok);
    }

    #[tokio::test]
    async fn run_shutdown_teardown_clamps_all_duration_max_budgets_without_panicking() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("teardown_all_max.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = make_test_coord(db.clone(), shutdown_rx.clone());

        let job_guard = coord.begin_job("task_sync", "d1", "Active Job", "sync", "running");
        let job_ctrl = job_guard.control();
        let job_ctrl_c = Arc::clone(&job_ctrl);
        let job_task = tokio::spawn(async move {
            let _guard = job_guard;
            job_ctrl_c.cancelled().await;
        });

        let mut sched_rx = shutdown_rx.clone();
        let scheduler_handle = tokio::spawn(async move {
            let _ = sched_rx.wait_for(|&v| v).await;
        });

        // All-MAX reserves leave bg_budget == Duration::ZERO, so only verify non-panicking clamping,
        // cancellation propagation, and finalization completion without asserting background drain timing.
        let report = run_shutdown_teardown(ShutdownTeardownContext {
            shutdown_tx,
            coord,
            db,
            scheduler_handle,
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            shutdown_started_at: None,
            budgets: ShutdownBudgets {
                total: Duration::MAX,
                http_drain_cap: Duration::MAX,
                log_flush_timeout: Duration::MAX,
                wal_checkpoint_timeout: Duration::MAX,
            },
        })
        .await;

        job_task.await.expect("active job should exit on cancel");
        assert!(*shutdown_rx.borrow());
        assert!(job_ctrl.is_cancelled());
        assert!(report.log_writer_drained);
        assert!(report.wal_checkpoint_ok);
    }
}
