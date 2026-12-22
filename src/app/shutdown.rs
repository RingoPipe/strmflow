use anyhow::Result;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use tokio::time::Instant;

pub(crate) const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(25);
const SHUTDOWN_HTTP_DRAIN_CAP: Duration = Duration::from_secs(5);
const SHUTDOWN_LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(3);
const SHUTDOWN_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const SHUTDOWN_RUNTIME_TEARDOWN_BUFFER: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
pub(crate) struct ShutdownBudgets {
    pub(crate) total: Duration,
    pub(crate) http_drain_cap: Duration,
    pub(crate) log_flush_timeout: Duration,
    pub(crate) wal_checkpoint_timeout: Duration,
}

impl Default for ShutdownBudgets {
    fn default() -> Self {
        Self {
            total: SHUTDOWN_DRAIN_TIMEOUT,
            http_drain_cap: SHUTDOWN_HTTP_DRAIN_CAP,
            log_flush_timeout: SHUTDOWN_LOG_FLUSH_TIMEOUT,
            wal_checkpoint_timeout: SHUTDOWN_WAL_CHECKPOINT_TIMEOUT,
        }
    }
}

impl ShutdownBudgets {
    pub(crate) fn finalization_reserve(&self) -> Duration {
        self.log_flush_timeout
            .saturating_add(self.wal_checkpoint_timeout)
            .min(self.total)
    }

    pub(crate) fn background_drain_budget(&self) -> Duration {
        self.total.saturating_sub(self.finalization_reserve())
    }
}

pub(crate) struct ShutdownTeardownContext {
    pub(crate) shutdown_tx: tokio::sync::watch::Sender<bool>,
    pub(crate) coord: SyncCoordinator,
    pub(crate) db: Database,
    pub(crate) scheduler_handle: tokio::task::JoinHandle<()>,
    pub(crate) webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    pub(crate) shutdown_started_at: Option<Instant>,
    pub(crate) budgets: ShutdownBudgets,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShutdownTeardownReport {
    pub(crate) scheduler_drained: bool,
    pub(crate) webhooks_drained: bool,
    pub(crate) background_tasks_drained: bool,
    pub(crate) coord_drained: bool,
    pub(crate) notify_drained: bool,
    pub(crate) log_writer_drained: bool,
    pub(crate) wal_checkpoint_ok: bool,
    pub(crate) wal_checkpoint: Option<(i64, i64, i64)>,
}

pub(crate) async fn serve_with_bounded_shutdown<F>(
    server_fut: F,
    signal_fired_rx: tokio::sync::oneshot::Receiver<()>,
    http_drain_cap: Duration,
) -> Result<bool>
where
    F: std::future::IntoFuture<Output = std::io::Result<()>>,
{
    let server_fut = server_fut.into_future();
    tokio::pin!(server_fut);
    tokio::select! {
        res = &mut server_fut => {
            res?;
            Ok(true)
        }
        _ = signal_fired_rx => {
            match tokio::time::timeout(http_drain_cap, server_fut).await {
                Ok(res) => {
                    res?;
                    Ok(true)
                }
                Err(_) => {
                    tracing::warn!(
                        "HTTP graceful drain exceeded {:?} cap; proceeding with background teardown",
                        http_drain_cap
                    );
                    Ok(false)
                }
            }
        }
    }
}

pub(crate) async fn checkpoint_wal_for_shutdown(
    db: &Database,
    timeout: Duration,
) -> (bool, Option<(i64, i64, i64)>) {
    let deadline = Instant::now() + timeout;
    let reader_drain_budget = timeout / 2;
    let readers_drained = db.drain_and_close_readers(reader_drain_budget).await;
    if !readers_drained {
        tracing::warn!(
            "Timed out draining active SQLite readers after {:?}; proceeding with shutdown WAL checkpoint",
            reader_drain_budget
        );
    }

    let checkpoint_budget = deadline.saturating_duration_since(Instant::now());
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
    // Ensure shutdown is broadcast even if the HTTP server exited without a signal.
    let _ = ctx.shutdown_tx.send(true);
    let started_at = ctx.shutdown_started_at.unwrap_or_else(Instant::now);
    let drain_deadline = started_at + ctx.budgets.total;
    let bg_deadline = drain_deadline
        .checked_sub(ctx.budgets.finalization_reserve())
        .unwrap_or(started_at);
    let bg_budget = bg_deadline.saturating_duration_since(Instant::now());

    let mut scheduler_handle = ctx.scheduler_handle;
    let mut pending_webhook_tasks = std::mem::take(&mut *ctx.webhook_tasks.lock());

    let scheduler_fut = async {
        match tokio::time::timeout(bg_budget, &mut scheduler_handle).await {
            Ok(res) => {
                strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
                true
            }
            Err(_) => {
                tracing::warn!("Timed out waiting for background scheduler task; aborting");
                scheduler_handle.abort();
                let res = scheduler_handle.await;
                strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
                false
            }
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
    let notify_budget = bg_deadline.saturating_duration_since(Instant::now());
    let notify_drained = ctx.coord.dispatcher.shutdown_drain(notify_budget).await;

    // Reserve finalization budget for buffered log writer and SQLite WAL checkpoint.
    let remaining = || drain_deadline.saturating_duration_since(Instant::now());
    let log_budget = ctx.budgets.log_flush_timeout.min(remaining());
    let log_writer_drained = ctx.coord.shutdown_log_writer_with_timeout(log_budget).await;

    let wal_budget = ctx.budgets.wal_checkpoint_timeout.min(remaining());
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

pub(crate) async fn drain_join_set(
    tasks: &mut tokio::task::JoinSet<()>,
    timeout: Duration,
    pool: &'static str,
    coord: Option<&SyncCoordinator>,
) -> bool {
    strmflow::metrics::drain_join_set(
        tasks,
        timeout,
        pool,
        coord.map(|c| c as &dyn strmflow::metrics::BackgroundPanicLogSink),
    )
    .await
}

pub(crate) fn compute_runtime_teardown_grace(
    shutdown_started_at: Option<std::time::Instant>,
    now: std::time::Instant,
    drain_timeout: Duration,
    buffer: Duration,
) -> Duration {
    match shutdown_started_at {
        Some(started_at) => {
            let elapsed = now.saturating_duration_since(started_at);
            drain_timeout.saturating_add(buffer).saturating_sub(elapsed)
        }
        None => buffer,
    }
}

pub(crate) fn shutdown_runtime_bounded(
    runtime: tokio::runtime::Runtime,
    grace: Duration,
    report: Option<ShutdownTeardownReport>,
) -> bool {
    let started = std::time::Instant::now();
    runtime.shutdown_timeout(grace);
    let elapsed = started.elapsed();
    let reached_cap = elapsed >= grace;
    if reached_cap {
        tracing::warn!(
            component = "runtime",
            grace_ms = grace.as_millis() as u64,
            elapsed_ms = elapsed.as_millis() as u64,
            scheduler_drained = report.map(|r| r.scheduler_drained),
            webhooks_drained = report.map(|r| r.webhooks_drained),
            background_tasks_drained = report.map(|r| r.background_tasks_drained),
            coord_drained = report.map(|r| r.coord_drained),
            notify_drained = report.map(|r| r.notify_drained),
            log_writer_drained = report.map(|r| r.log_writer_drained),
            wal_checkpoint_ok = report.map(|r| r.wal_checkpoint_ok),
            "Tokio runtime teardown reached grace cap with stalled blocking tasks still active; proceeding with process exit"
        );
    }
    !reached_cap
}

pub(crate) async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            tracing::info!("Received Ctrl+C (SIGINT), shutting down StrmFlow gracefully...");
        }
        _ = terminate => {
            tracing::info!("Received SIGTERM, shutting down StrmFlow gracefully...");
        }
    }
}
