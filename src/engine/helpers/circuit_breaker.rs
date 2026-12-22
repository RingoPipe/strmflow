use super::super::SyncCoordinator;
use crate::models::CircuitBreakerMeta;

/// Disk-scan requirement for evaluating [`SyncCoordinator::should_trigger_circuit_breaker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerScanRequirement {
    /// `total_existing_strms` cannot change the circuit breaker outcome or alert message.
    NotNeeded,
    /// Counting surviving `.strm` files can stop once this many files are observed.
    Bounded(usize),
    /// A full count across all mapping roots is required for an exact trigger message or bound.
    Unbounded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerReason {
    Wipeout,
    Count,
    Ratio,
}

impl CircuitBreakerReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wipeout => "wipeout",
            Self::Count => "count",
            Self::Ratio => "ratio",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CircuitBreakerTrigger {
    pub reason: CircuitBreakerReason,
    pub message: String,
    pub meta: CircuitBreakerMeta,
}

impl SyncCoordinator {
    /// Determines the minimum disk-scan budget needed to preserve exact equivalence with
    /// [`Self::should_trigger_circuit_breaker`].
    pub fn circuit_breaker_scan_requirement(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        planned_deletes: usize,
        planned_creates: usize,
    ) -> CircuitBreakerScanRequirement {
        if !enabled || planned_deletes == 0 {
            return CircuitBreakerScanRequirement::NotNeeded;
        }
        let net_deletes = planned_deletes.saturating_sub(planned_creates);
        if net_deletes == 0 {
            return CircuitBreakerScanRequirement::NotNeeded;
        }

        let wipeout_limit = if net_deletes >= 20 {
            match net_deletes.checked_add(1) {
                Some(limit) => Some(limit),
                None => return CircuitBreakerScanRequirement::Unbounded,
            }
        } else {
            None
        };

        // When net_deletes exceeds max_delete_count, the ratio branch is unreachable; only
        // the 20-file wipeout check can preempt the count-limit alert message.
        if net_deletes > max_delete_count {
            return match wipeout_limit {
                Some(limit) => CircuitBreakerScanRequirement::Bounded(limit),
                None => CircuitBreakerScanRequirement::NotNeeded,
            };
        }

        let mut required_limit = wipeout_limit;
        let ratio_floor = 50usize.min(max_delete_count.max(1));
        if net_deletes >= ratio_floor && !max_delete_ratio.is_nan() {
            if max_delete_ratio <= 0.0 {
                return CircuitBreakerScanRequirement::Unbounded;
            }
            if (net_deletes as f64 / 100.0) > max_delete_ratio {
                let raw = (net_deletes as f64 / max_delete_ratio).ceil();
                let max_exact_f64_int = ((1u64 << 53) as f64).min(usize::MAX as f64);
                if !raw.is_finite() || raw >= max_exact_f64_int {
                    return CircuitBreakerScanRequirement::Unbounded;
                }
                let mut ratio_safe_limit = (raw as usize).max(100);
                while (net_deletes as f64 / ratio_safe_limit as f64) > max_delete_ratio {
                    match ratio_safe_limit.checked_add(1) {
                        Some(next) => ratio_safe_limit = next,
                        None => return CircuitBreakerScanRequirement::Unbounded,
                    }
                }
                while ratio_safe_limit > 100
                    && (net_deletes as f64 / (ratio_safe_limit - 1) as f64) <= max_delete_ratio
                {
                    ratio_safe_limit -= 1;
                }
                required_limit = Some(match required_limit {
                    Some(existing) => existing.max(ratio_safe_limit),
                    None => ratio_safe_limit,
                });
            }
        }

        match required_limit {
            Some(limit) => CircuitBreakerScanRequirement::Bounded(limit),
            None => CircuitBreakerScanRequirement::NotNeeded,
        }
    }

    /// Smart anti-wipeout circuit breaker evaluation.
    /// - Uses net deletes (`planned_deletes - planned_creates`) so show renames / moves never false-trigger.
    /// - Percentage guard requires both a meaningful library (`total_existing >= 100`) and a minimum floor (`>= 50` net deletes)
    ///   so deleting 1~2 regular shows (12~48 eps) never interrupts daily usage.
    /// - Still catches 100% library wipeouts even on smaller tasks (`total_existing >= 20 && net_deletes >= total_existing`).
    pub fn should_trigger_circuit_breaker(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        planned_deletes: usize,
        planned_creates: usize,
        total_existing_strms: usize,
    ) -> Option<CircuitBreakerTrigger> {
        let net_deletes = planned_deletes.saturating_sub(planned_creates);
        Self::evaluate_circuit_breaker_with_window(
            enabled,
            max_delete_count,
            max_delete_ratio,
            net_deletes,
            0,
            0,
            total_existing_strms,
        )
    }

    pub fn evaluate_circuit_breaker_with_window(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        current_net_deletes: usize,
        recent_net_deletes: usize,
        window_minutes: u16,
        total_existing_strms: usize,
    ) -> Option<CircuitBreakerTrigger> {
        if !enabled || current_net_deletes == 0 {
            return None;
        }
        let effective_net_deletes = current_net_deletes.saturating_add(recent_net_deletes);
        let has_window = recent_net_deletes > 0 && window_minutes > 0;
        let safe_ratio = if max_delete_ratio.is_finite() && max_delete_ratio >= 0.0 {
            max_delete_ratio
        } else {
            0.0
        };
        if total_existing_strms >= 20 && effective_net_deletes >= total_existing_strms {
            let message = if has_window {
                format!(
                    "清空保护 · {}m 累计净删 {}/{} STRM（本次 {} / 前序 {}）",
                    window_minutes,
                    effective_net_deletes,
                    total_existing_strms,
                    current_net_deletes,
                    recent_net_deletes
                )
            } else {
                format!(
                    "清空保护 · 拟清空 {}/{} 存量 STRM",
                    effective_net_deletes, total_existing_strms
                )
            };
            return Some(CircuitBreakerTrigger {
                reason: CircuitBreakerReason::Wipeout,
                message,
                meta: CircuitBreakerMeta {
                    rule: CircuitBreakerReason::Wipeout.as_str().to_string(),
                    source: None,
                    current_net_deletes,
                    recent_net_deletes,
                    window_minutes: if has_window { window_minutes } else { 0 },
                    threshold_count: max_delete_count,
                    threshold_ratio: safe_ratio,
                    total_existing_strms,
                },
            });
        }
        if effective_net_deletes > max_delete_count {
            let message = if has_window {
                format!(
                    "数量熔断 · {}m 累计净删 {}/{}（本次 {} / 前序 {}）",
                    window_minutes,
                    effective_net_deletes,
                    max_delete_count,
                    current_net_deletes,
                    recent_net_deletes
                )
            } else {
                format!(
                    "数量熔断 · 净删 {}/{} STRM",
                    effective_net_deletes, max_delete_count
                )
            };
            return Some(CircuitBreakerTrigger {
                reason: CircuitBreakerReason::Count,
                message,
                meta: CircuitBreakerMeta {
                    rule: CircuitBreakerReason::Count.as_str().to_string(),
                    source: None,
                    current_net_deletes,
                    recent_net_deletes,
                    window_minutes: if has_window { window_minutes } else { 0 },
                    threshold_count: max_delete_count,
                    threshold_ratio: safe_ratio,
                    total_existing_strms: 0,
                },
            });
        }
        let ratio_floor = 50usize.min(max_delete_count.max(1));
        if total_existing_strms >= 100 && effective_net_deletes >= ratio_floor {
            let ratio = effective_net_deletes as f64 / total_existing_strms as f64;
            if max_delete_ratio.is_finite() && ratio > safe_ratio {
                let message = if has_window {
                    format!(
                        "比例熔断 · {}m 累计净删 {}/{}（{:.1}% > {:.0}%，本次 {} / 前序 {}）",
                        window_minutes,
                        effective_net_deletes,
                        total_existing_strms,
                        ratio * 100.0,
                        safe_ratio * 100.0,
                        current_net_deletes,
                        recent_net_deletes
                    )
                } else {
                    format!(
                        "比例熔断 · 净删 {}/{}（{:.1}% > {:.0}%）",
                        effective_net_deletes,
                        total_existing_strms,
                        ratio * 100.0,
                        safe_ratio * 100.0
                    )
                };
                return Some(CircuitBreakerTrigger {
                    reason: CircuitBreakerReason::Ratio,
                    message,
                    meta: CircuitBreakerMeta {
                        rule: CircuitBreakerReason::Ratio.as_str().to_string(),
                        source: None,
                        current_net_deletes,
                        recent_net_deletes,
                        window_minutes: if has_window { window_minutes } else { 0 },
                        threshold_count: max_delete_count,
                        threshold_ratio: safe_ratio,
                        total_existing_strms,
                    },
                });
            }
        }
        None
    }
}
