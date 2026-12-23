use super::budgets::ShutdownTeardownReport;
use std::time::Duration;
use strmflow::engine::SyncCoordinator;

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
