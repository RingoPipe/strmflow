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

#[test]
fn scan_requirement_handles_count_exceeded_nan_negative_and_overflow_bounds() {
    // Exceeds max_delete_count below 20 wipeout floor: no disk scan needed
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 10, 0.15, 15, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    // Exceeds max_delete_count at/above 20 wipeout floor: bounded to net_deletes + 1
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 10, 0.15, 25, 0),
        CircuitBreakerScanRequirement::Bounded(26)
    );
    // NaN ratio disables ratio guard, leaving only wipeout bound when net_deletes >= 20
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, f64::NAN, 60, 0),
        CircuitBreakerScanRequirement::Bounded(61)
    );
    // Negative ratio requires unbounded scan once ratio floor is met
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, -0.5, 50, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
    // Small max_delete_count lowers ratio_floor from 50 to max_delete_count
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 15, 0.10, 15, 0),
        CircuitBreakerScanRequirement::Bounded(150)
    );
    // Overflowing net_deletes + 1 falls back to Unbounded
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, usize::MAX, 0.5, usize::MAX, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
    // Infinite ratios disable the ratio guard just like evaluate_circuit_breaker_with_window
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, f64::NEG_INFINITY, 60, 0),
        CircuitBreakerScanRequirement::Bounded(61)
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, f64::INFINITY, 60, 0),
        CircuitBreakerScanRequirement::Bounded(61)
    );
}

#[test]
fn evaluate_with_window_respects_zero_current_deletes_wipeout_floor_and_nan_ratio() {
    // Zero current net deletes never triggers even with high recent window deletes
    assert!(
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 50, 0.1, 0, 500, 15, 100)
            .is_none()
    );
    // 19 existing files is below the 20-file wipeout protection floor
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 19, 0, 19).is_none());
    // 20 existing files triggers wipeout protection
    let wipeout = SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 20, 0, 20)
        .expect("20/20 should trigger wipeout");
    assert_eq!(wipeout.reason, CircuitBreakerReason::Wipeout);
    // NaN max_delete_ratio never triggers the ratio branch
    assert!(
        SyncCoordinator::should_trigger_circuit_breaker(true, 200, f64::NAN, 60, 0, 100).is_none()
    );
    // Negative max_delete_ratio sanitizes to 0.0 and triggers ratio branch once floor is met
    let neg_ratio = SyncCoordinator::should_trigger_circuit_breaker(true, 200, -1.0, 50, 0, 1000)
        .expect("negative ratio should sanitize to 0.0 and trigger");
    assert_eq!(neg_ratio.reason, CircuitBreakerReason::Ratio);
    assert_eq!(neg_ratio.meta.threshold_ratio, 0.0);
}
