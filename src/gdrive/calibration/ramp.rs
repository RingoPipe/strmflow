use super::state::{RampDecision, RampUpCalibrator};

impl RampUpCalibrator {
    /// Fast proportional ramp-up ladder so high-capacity carriers explore the full curve within ~20s:
    /// - Single account (cap 16): 2 -> 4 -> 8 -> 12 -> 16
    /// - 50-SA pool (cap 200): 16 -> 32 -> 64 -> 96 -> 144 -> 200
    pub fn next_ramp_step(current: usize, max_avail: usize) -> usize {
        let next = if current < 4 {
            4
        } else if current < 8 {
            8
        } else if current < 16 {
            (current + 4).min(16)
        } else if current < 64 {
            current * 2
        } else {
            current.saturating_add((current / 2).max(16))
        };
        next.min(max_avail.max(1))
    }

    pub fn evaluate_window(
        &mut self,
        delta_nodes: usize,
        delta_pages: usize,
        window_secs: f64,
        delta_rate_limits: usize,
    ) -> RampDecision {
        if self.locked || !window_secs.is_finite() || window_secs <= 0.1 {
            return RampDecision::KeepMeasuring;
        }
        let cap = self.max_avail.max(1);
        self.windows_seen = self.windows_seen.saturating_add(1);
        let nps = delta_nodes as f64 / window_secs;
        let avg_per_page = if delta_pages > 0 {
            delta_nodes as f64 / delta_pages as f64
        } else {
            0.0
        };

        // Backoff and lock on meaningful 429 / 403 rate-limiting (>= 3% error rate or >= 6 hits in one 8s window),
        // ignoring isolated <1% transient Drive list noise at high stream counts.
        let total_attempts = delta_pages.saturating_add(delta_rate_limits).max(1);
        let meaningful_rl = delta_rate_limits > 0
            && (delta_rate_limits >= 6
                || delta_rate_limits.saturating_mul(100) >= total_attempts.saturating_mul(3));
        if meaningful_rl {
            self.locked = true;
            let safe_w = self
                .prev_workers
                .max(2)
                .min(self.current_workers.max(1))
                .min(cap)
                .max(1);
            self.best_workers = safe_w;
            self.current_workers = safe_w;
            return RampDecision::BackoffAndLock(safe_w);
        }

        // First sampling window establishes baseline throughput, then scales up one step.
        if self.windows_seen == 1 {
            self.best_nps = nps;
            self.best_workers = self.current_workers.clamp(1, cap);
            if self.current_workers < cap {
                self.prev_workers = self.current_workers.clamp(1, cap);
                self.current_workers = Self::next_ramp_step(self.current_workers, cap);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // Meaningful throughput gain (>= +8%) with healthy page density (>= 200 nodes/page).
        if nps >= self.best_nps * 1.08 && avg_per_page >= 200.0 {
            self.best_nps = nps;
            self.best_workers = self.current_workers.clamp(1, cap);
            self.stalled_windows = 0;
            if self.current_workers < cap {
                self.prev_workers = self.current_workers.clamp(1, cap);
                self.current_workers = Self::next_ramp_step(self.current_workers, cap);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // Flat/degraded throughput or fragmented empty shards: confirm over 2 consecutive windows.
        self.stalled_windows = self.stalled_windows.saturating_add(1);
        if self.stalled_windows >= 2 {
            self.locked = true;
            self.best_workers = self.best_workers.clamp(1, cap);
            self.current_workers = self.best_workers;
            return RampDecision::PlateauLock(self.best_workers);
        }
        RampDecision::KeepMeasuring
    }
}
