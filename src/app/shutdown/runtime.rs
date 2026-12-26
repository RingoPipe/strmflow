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
            grace_ms = u64::try_from(grace.as_millis()).unwrap_or(u64::MAX),
            elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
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

#[cfg(test)]
mod tests {
    use super::{compute_runtime_teardown_grace, drain_join_set, shutdown_runtime_bounded};
    use std::time::{Duration, Instant};

    #[test]
    fn compute_runtime_teardown_grace_handles_boundaries_and_overflow() {
        let base = Instant::now();
        let drain_timeout = Duration::from_secs(25);
        let buffer = Duration::from_secs(2);

        // Zero elapsed returns full drain_timeout + buffer.
        assert_eq!(
            compute_runtime_teardown_grace(Some(base), base, drain_timeout, buffer),
            Duration::from_secs(27)
        );

        // Monotonic clock skew (now < started_at) saturates elapsed to zero.
        let future_started = base + Duration::from_secs(5);
        assert_eq!(
            compute_runtime_teardown_grace(Some(future_started), base, drain_timeout, buffer),
            Duration::from_secs(27)
        );

        // Exact drain_timeout elapsed leaves exactly buffer.
        assert_eq!(
            compute_runtime_teardown_grace(Some(base), base + drain_timeout, drain_timeout, buffer),
            buffer
        );

        // Exact drain_timeout + buffer elapsed saturates to zero.
        assert_eq!(
            compute_runtime_teardown_grace(
                Some(base),
                base + drain_timeout + buffer,
                drain_timeout,
                buffer
            ),
            Duration::ZERO
        );

        // Saturating addition avoids panic at Duration::MAX.
        assert_eq!(
            compute_runtime_teardown_grace(Some(base), base, Duration::MAX, Duration::from_secs(5)),
            Duration::MAX
        );

        // None with zero buffer returns zero.
        assert_eq!(
            compute_runtime_teardown_grace(None, base, drain_timeout, Duration::ZERO),
            Duration::ZERO
        );
    }

    #[tokio::test]
    async fn drain_join_set_handles_empty_completed_and_timed_out_sets() {
        let mut empty = tokio::task::JoinSet::new();
        assert!(drain_join_set(&mut empty, Duration::ZERO, "empty", None).await);

        let mut completing = tokio::task::JoinSet::new();
        completing.spawn(async {});
        completing.spawn(async {
            tokio::task::yield_now().await;
        });
        assert!(drain_join_set(&mut completing, Duration::from_secs(2), "ok", None).await);
        assert!(completing.is_empty());

        let mut stalled = tokio::task::JoinSet::new();
        stalled.spawn(async {
            std::future::pending::<()>().await;
        });
        assert!(!drain_join_set(&mut stalled, Duration::ZERO, "stalled", None).await);
        assert!(stalled.is_empty());
    }

    #[test]
    fn shutdown_runtime_bounded_zero_grace_reports_cap_reached() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(!shutdown_runtime_bounded(rt, Duration::ZERO, None));
    }

    #[test]
    fn shutdown_runtime_bounded_idle_runtime_completes_within_grace() {
        use super::super::budgets::ShutdownTeardownReport;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let report = ShutdownTeardownReport {
            scheduler_drained: true,
            webhooks_drained: true,
            background_tasks_drained: true,
            coord_drained: true,
            notify_drained: true,
            log_writer_drained: true,
            wal_checkpoint_ok: true,
            wal_checkpoint: Some((0, 0, 0)),
        };
        assert!(shutdown_runtime_bounded(
            rt,
            Duration::from_secs(2),
            Some(report)
        ));
    }
}
