use std::time::Duration;

pub(super) const WAL_CHECKPOINT_INTERRUPT_GRACE: Duration = Duration::from_millis(500);
pub(super) const MAX_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(24 * 3600);

/// Clamp extreme caller timeouts so monotonic Instant addition and tokio::time::timeout never panic.
pub(super) fn clamp_checkpoint_timeout(timeout: Duration) -> Duration {
    timeout.min(MAX_WAL_CHECKPOINT_TIMEOUT)
}

/// Keep SQLite's busy-retry budget strictly shorter than the async timeout so
/// contended checkpoints unwind and release writer_sem before timeout expiry.
pub(super) fn compute_busy_budget(remaining: Duration) -> Duration {
    if remaining > Duration::from_millis(20) {
        remaining.saturating_sub(Duration::from_millis(10))
    } else {
        (remaining / 2).max(Duration::from_millis(1))
    }
}

pub(super) fn busy_retry_step(tries: i32) -> Duration {
    let step_ms: u64 = match tries {
        0 => 1,
        1 => 2,
        2 => 5,
        3 => 10,
        _ => 20,
    };
    Duration::from_millis(step_ms)
}

pub(super) fn should_report_checkpoint_timeout(
    busy: i64,
    busy_timed_out: bool,
    cancelled: bool,
) -> bool {
    busy != 0 && (busy_timed_out || cancelled)
}
