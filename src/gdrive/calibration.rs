use super::GoogleDriveHub;
use crate::models::GoogleAccount;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDecision {
    ScaleUp(usize),
    BackoffAndLock(usize),
    PlateauLock(usize),
    KeepMeasuring,
}

#[derive(Debug, Clone)]
pub struct RampUpCalibrator {
    pub max_avail: usize,
    pub current_workers: usize,
    pub prev_workers: usize,
    pub best_workers: usize,
    pub best_nps: f64,
    pub stalled_windows: u8,
    pub windows_seen: u32,
    pub locked: bool,
}

/// Counts distinct GCP / OAuth API quota projects represented by enabled accounts in a carrier.
/// Each GCP project gets an independent Drive API project quota (~200 QPS sustained).
pub fn count_distinct_projects(accounts: &[GoogleAccount]) -> usize {
    let mut projects = HashSet::new();
    for acc in accounts.iter().filter(|a| a.enabled) {
        if acc.is_service_account() {
            let pid = acc.sa_project_id.trim();
            if !pid.is_empty() {
                projects.insert(format!("gcp:{}", pid.to_ascii_lowercase()));
            } else if let Some(inferred) =
                GoogleDriveHub::extract_gcp_project_from_sa_email(&acc.email)
            {
                projects.insert(format!("gcp:{}", inferred.to_ascii_lowercase()));
            } else {
                projects.insert(format!("sa:{}", acc.id));
            }
        } else {
            let cid = acc.client_id.trim();
            if !cid.is_empty() {
                projects.insert(format!("oauth:{}", cid));
            } else {
                projects.insert(format!("oauth:{}", acc.id));
            }
        }
    }
    projects.len().max(1)
}

/// Empirically calibrated recommended tree-list (`files.list`) stream cap for a carrier.
/// - Single account (SA or OAuth): 16 streams (~10-11 QPS, <1% transient 403 over 60s).
/// - Multi-account pool: min(max(16, N*8), P*200, 512) respecting the 200 QPS/project sustained wall.
pub fn recommended_tree_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        16
    } else {
        (n * 8).max(16).min(p * 200).min(512)
    }
}

/// Absolute safety upper bound when a user explicitly overrides the recommended tree stream cap.
pub fn hard_tree_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        36
    } else {
        512
    }
}

/// Empirically calibrated recommended metadata download (`alt=media`) stream cap.
/// Balances the lenient object-download API against local small-file write IOPS (128 streams/project sweet spot).
pub fn recommended_meta_download_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        24
    } else {
        (n * 8).max(24).min(p * 128).min(256)
    }
}

/// Absolute safety upper bound when overriding metadata download stream cap.
pub fn hard_meta_download_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        48
    } else {
        320
    }
}

/// Auto-adaptive default metadata download streams within the effective cap.
pub fn auto_meta_download_streams(
    n_accounts: usize,
    n_projects: usize,
    cap_override: usize,
) -> usize {
    let hard = hard_meta_download_stream_cap(n_accounts);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_meta_download_stream_cap(n_accounts, n_projects)
    };
    let base = match n_accounts {
        0 | 1 => 16,
        2..=10 => (n_accounts * 6).min(48),
        _ => (n_accounts * 4).min(96),
    };
    base.clamp(1, cap.max(1))
}

/// Empirically calibrated recommended cloud write/mutation stream cap.
/// Single writable account: 6 streams; multi-account pool caps at 12 streams (~7.5 ops/s Shared Drive write lock).
pub fn recommended_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        6
    } else {
        (4 + n_writable * 2).min(12)
    }
}

/// Absolute safety upper bound when overriding cloud write stream cap.
pub fn hard_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        8
    } else {
        16
    }
}

/// Auto-adaptive default cloud write/mutation streams within the effective cap.
pub fn auto_cloud_write_streams(n_writable: usize, cap_override: usize) -> usize {
    let hard = hard_cloud_write_stream_cap(n_writable);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_cloud_write_stream_cap(n_writable)
    };
    let base = match n_writable {
        0 | 1 => 4,
        2..=3 => 6,
        _ => 8,
    };
    base.clamp(1, cap.max(1))
}

impl RampUpCalibrator {
    pub fn new(max_avail: usize) -> Self {
        Self::new_with_start(2, max_avail)
    }

    pub fn new_with_start(start_workers: usize, max_avail: usize) -> Self {
        let cap = max_avail.max(1);
        let start = start_workers.clamp(1, cap);
        Self {
            max_avail: cap,
            current_workers: start,
            prev_workers: start,
            best_workers: start,
            best_nps: 0.0,
            stalled_windows: 0,
            windows_seen: 0,
            locked: cap <= 1,
        }
    }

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
            current + (current / 2).max(16)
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
        if self.locked || window_secs <= 0.1 {
            return RampDecision::KeepMeasuring;
        }
        self.windows_seen += 1;
        let nps = delta_nodes as f64 / window_secs;
        let avg_per_page = if delta_pages > 0 {
            delta_nodes as f64 / delta_pages as f64
        } else {
            0.0
        };

        // 1. Backoff and lock on meaningful 429 / 403 rate-limiting (>= 3% error rate or >= 6 hits in one 8s window),
        //    ignoring isolated <1% transient Drive list noise at high stream counts.
        let total_attempts = delta_pages.saturating_add(delta_rate_limits).max(1);
        let meaningful_rl = delta_rate_limits > 0
            && (delta_rate_limits >= 6
                || delta_rate_limits.saturating_mul(100) >= total_attempts.saturating_mul(3));
        if meaningful_rl {
            self.locked = true;
            let safe_w = self
                .prev_workers
                .max(2)
                .min(self.current_workers)
                .min(self.max_avail)
                .max(1);
            self.best_workers = safe_w;
            self.current_workers = safe_w;
            return RampDecision::BackoffAndLock(safe_w);
        }

        // 2. First sampling window establishes baseline throughput, then scales up one step
        if self.windows_seen == 1 {
            self.best_nps = nps;
            self.best_workers = self.current_workers;
            if self.current_workers < self.max_avail {
                self.prev_workers = self.current_workers;
                self.current_workers = Self::next_ramp_step(self.current_workers, self.max_avail);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // 3. Meaningful throughput gain (>= +8%) with healthy page density (>= 200 nodes/page)
        if nps >= self.best_nps * 1.08 && avg_per_page >= 200.0 {
            self.best_nps = nps;
            self.best_workers = self.current_workers;
            self.stalled_windows = 0;
            if self.current_workers < self.max_avail {
                self.prev_workers = self.current_workers;
                self.current_workers = Self::next_ramp_step(self.current_workers, self.max_avail);
                return RampDecision::ScaleUp(self.current_workers);
            }
            self.locked = true;
            return RampDecision::PlateauLock(self.best_workers);
        }

        // 4. Flat/degraded throughput or fragmented empty shards: confirm over 2 consecutive windows
        self.stalled_windows += 1;
        if self.stalled_windows >= 2 {
            self.locked = true;
            self.current_workers = self.best_workers;
            return RampDecision::PlateauLock(self.best_workers);
        }
        RampDecision::KeepMeasuring
    }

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
                GoogleDriveHub::recommended_workers_for_nodes(total_nodes_pulled as i64)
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
