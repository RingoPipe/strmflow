use super::budgets::{ShutdownTeardownContext, ShutdownTeardownReport};
use std::time::Duration;
use strmflow::db::Database;
use tokio::time::Instant;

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
