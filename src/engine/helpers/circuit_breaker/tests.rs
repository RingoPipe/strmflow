use super::super::super::SyncCoordinator;
use super::{CircuitBreakerReason, CircuitBreakerScanRequirement};

#[test]
fn reason_as_str_matches_expected_labels() {
    assert_eq!(CircuitBreakerReason::Wipeout.as_str(), "wipeout");
    assert_eq!(CircuitBreakerReason::Count.as_str(), "count");
    assert_eq!(CircuitBreakerReason::Ratio.as_str(), "ratio");
}

#[test]
fn scan_requirement_handles_disabled_zero_and_bounded_thresholds() {
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(false, 200, 0.15, 500, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 25, 25),
        CircuitBreakerScanRequirement::NotNeeded
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 20, 0),
        CircuitBreakerScanRequirement::Bounded(21)
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.0, 50, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
}

#[test]
fn evaluate_triggers_wipeout_count_and_ratio_in_priority_order() {
    let wipeout = SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 25, 0, 25)
        .expect("full library wipeout should trigger");
    assert_eq!(wipeout.reason, CircuitBreakerReason::Wipeout);
    assert_eq!(wipeout.meta.rule, "wipeout");
    assert_eq!(wipeout.meta.total_existing_strms, 25);

    let count = SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 201, 0, 5000)
        .expect("exceeding max_delete_count should trigger");
    assert_eq!(count.reason, CircuitBreakerReason::Count);
    assert_eq!(count.meta.rule, "count");
    assert_eq!(count.meta.total_existing_strms, 0);

    let ratio =
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 200, 0.15, 10, 50, 15, 300)
            .expect("windowed ratio breach should trigger");
    assert_eq!(ratio.reason, CircuitBreakerReason::Ratio);
    assert_eq!(ratio.meta.rule, "ratio");
    assert_eq!(ratio.meta.window_minutes, 15);
    assert_eq!(ratio.meta.current_net_deletes, 10);
    assert_eq!(ratio.meta.recent_net_deletes, 50);
}
