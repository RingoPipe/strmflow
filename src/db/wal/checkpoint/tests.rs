use super::policy::{busy_retry_step, compute_busy_budget, should_report_checkpoint_timeout};
use super::stats::{report_best_effort_checkpoint_result, wal_file_path};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn compute_busy_budget_leaves_headroom_below_remaining_timeout() {
    assert_eq!(
        compute_busy_budget(Duration::from_millis(120)),
        Duration::from_millis(110)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(21)),
        Duration::from_millis(11)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(20)),
        Duration::from_millis(10)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(1)),
        Duration::from_millis(1)
    );
}

#[test]
fn busy_retry_step_follows_expected_backoff_schedule() {
    assert_eq!(busy_retry_step(0), Duration::from_millis(1));
    assert_eq!(busy_retry_step(1), Duration::from_millis(2));
    assert_eq!(busy_retry_step(2), Duration::from_millis(5));
    assert_eq!(busy_retry_step(3), Duration::from_millis(10));
    assert_eq!(busy_retry_step(4), Duration::from_millis(20));
    assert_eq!(busy_retry_step(100), Duration::from_millis(20));
}

#[test]
fn should_report_checkpoint_timeout_requires_busy_and_timeout_or_cancel() {
    assert!(!should_report_checkpoint_timeout(0, true, true));
    assert!(!should_report_checkpoint_timeout(1, false, false));
    assert!(should_report_checkpoint_timeout(1, true, false));
    assert!(should_report_checkpoint_timeout(1, false, true));
}

#[test]
fn wal_file_path_appends_wal_suffix_without_replacing_extension() {
    assert_eq!(
        wal_file_path(Path::new("/var/lib/strmflow/data.db")),
        PathBuf::from("/var/lib/strmflow/data.db-wal")
    );
}

#[test]
fn report_best_effort_checkpoint_result_maps_busy_and_errors_to_false() {
    assert!(report_best_effort_checkpoint_result("test", Ok((0, 4, 4))));
    assert!(!report_best_effort_checkpoint_result("test", Ok((1, 4, 2))));
    assert!(!report_best_effort_checkpoint_result(
        "test",
        Err(anyhow::anyhow!("boom"))
    ));
}
