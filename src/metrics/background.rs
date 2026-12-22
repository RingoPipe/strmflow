use metrics::counter;
use std::time::Duration;

pub fn record_background_task_panic(pool: &'static str) {
    counter!("strmflow_background_task_panics_total", "pool" => pool).increment(1);
}

pub fn record_background_error(component: &'static str, kind: &'static str) {
    counter!(
        "strmflow_background_errors_total",
        "component" => component,
        "kind" => kind
    )
    .increment(1);
}

pub fn record_watch_renewal(outcome: &'static str) {
    counter!("strmflow_watch_renewals_total", "outcome" => outcome).increment(1);
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

/// Sink for forwarding background task panic alerts to a live log stream without
/// coupling `metrics` to `engine::SyncCoordinator`.
pub trait BackgroundPanicLogSink: Sync {
    fn emit_background_panic_log(&self, pool: &'static str, message: &str);
}

/// Inspects a `JoinError` from a `JoinSet` or `JoinHandle`, logging and counting panics while
/// ignoring cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_error(
    pool: &'static str,
    join_err: tokio::task::JoinError,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    if !join_err.is_panic() {
        return false;
    }
    let msg = panic_payload_message(join_err.into_panic());
    tracing::error!(
        pool = pool,
        panic = %msg,
        "Background task panicked in '{}' pool: {}",
        pool,
        msg
    );
    record_background_task_panic(pool);
    if let Some(sink) = log_sink {
        sink.emit_background_panic_log(pool, &msg);
    }
    true
}

/// Inspects a completed `JoinSet` task result, logging and counting panics while ignoring
/// cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_result(
    pool: &'static str,
    res: std::result::Result<(), tokio::task::JoinError>,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    match res {
        Ok(()) => false,
        Err(join_err) => record_join_error(pool, join_err, log_sink),
    }
}

/// Reaps all already-finished tasks from a `JoinSet`, logging and counting any task panics.
/// Returns the number of panics observed.
pub fn reap_join_set_finished(
    tasks: &mut tokio::task::JoinSet<()>,
    pool: &'static str,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> usize {
    let mut panics = 0usize;
    while let Some(res) = tasks.try_join_next() {
        if record_join_result(pool, res, log_sink) {
            panics += 1;
        }
    }
    panics
}

/// Drains a `JoinSet` within `timeout`, aborting remaining tasks on timeout and reaping any
/// task panics observed during draining or post-abort cleanup.
pub async fn drain_join_set(
    tasks: &mut tokio::task::JoinSet<()>,
    timeout: Duration,
    pool: &'static str,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    if tasks.is_empty() {
        return true;
    }
    let drained = tokio::time::timeout(timeout, async {
        while let Some(res) = tasks.join_next().await {
            record_join_result(pool, res, log_sink);
        }
    })
    .await
    .is_ok();
    if !drained {
        let remaining = tasks.len();
        tracing::warn!(
            "Timed out waiting for {} {} task(s) to exit; aborting remaining tasks",
            remaining,
            pool
        );
        tasks.abort_all();
        while let Some(res) = tasks.join_next().await {
            record_join_result(pool, res, log_sink);
        }
    }
    drained
}
