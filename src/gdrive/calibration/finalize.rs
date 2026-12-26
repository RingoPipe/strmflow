use super::state::RampUpCalibrator;

impl RampUpCalibrator {
    /// Computes final calibrated stream count and whether calibration is fully finalized (`true`)
    /// or still has headroom for an optional user-triggered continuation round (`false`):
    /// - Already locked by plateau/rate-limit/ceiling -> `(best_workers, true)`
    /// - Fast drive finishing within `<= 8.5s` -> stop early & finalize at the active stream count
    ///   (pushing higher on a 5-second drive adds shard overhead for negligible gain)
    /// - Slower drive (>8.5s) finishing before hitting plateau, rate-limit, or `max_avail` ->
    ///   persist the highest verified stream count as active baseline with `finalized = false` so
    ///   normal pulls run stably at this speed and the user can optionally click "Continue probing".
    pub fn finalize_calibration(
        &self,
        total_nodes_pulled: usize,
        elapsed_secs: f64,
    ) -> (usize, bool) {
        let cap = self.max_avail.max(1);
        if self.locked {
            return (self.best_workers.clamp(1, cap), true);
        }
        let reached = self.current_workers.max(self.best_workers).clamp(1, cap);
        if reached >= cap {
            return (cap, true);
        }
        if elapsed_secs <= 8.5 {
            // Fast/short drive: already finishes in a few seconds; lock cleanly without chasing diminishing returns.
            let settled = if self.windows_seen == 0 {
                let nodes_i64 = i64::try_from(total_nodes_pulled).unwrap_or(i64::MAX);
                super::super::recommended_workers_for_nodes(nodes_i64)
                    .unwrap_or(reached)
                    .min(reached)
                    .clamp(1, cap)
            } else {
                reached
            };
            return (settled, true);
        }
        // Finished before reaching plateau, rate limit, or cap -> keep highest verified stream as
        // baseline (`finalized = false`) so user can either keep it if satisfied or continue next round.
        (reached, false)
    }

    /// Backwards-compatible helper returning only the stream count.
    pub fn finalize_locked_workers(&self, total_nodes_pulled: usize) -> usize {
        self.finalize_calibration(total_nodes_pulled, 5.0).0
    }
}
