use super::super::super::SyncCoordinator;
use super::CircuitBreakerScanRequirement;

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
        if net_deletes >= ratio_floor && max_delete_ratio.is_finite() {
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
}
