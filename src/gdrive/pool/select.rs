use super::{AccountCallGuard, GdrivePoolClient};
use crate::gdrive::PoolState;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::anyhow;
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gdrive) enum PoolSelectionOutcome {
    Ready(usize),
    AllCooling { earliest_until: Instant },
    Unavailable,
}

pub(in crate::gdrive) enum PoolBeginOutcome {
    Ready(usize, AccountCallGuard),
    AllCooling { earliest_until: Instant },
    Unavailable,
}

struct PoolSelectRequest<'a> {
    pool_key: &'a str,
    strategy: PoolScheduleStrategy,
    candidates: &'a [GoogleAccount],
    drive_id: &'a str,
    exclude_ids: &'a HashSet<String>,
    require_write: bool,
}

fn select_candidate_index_locked(
    pool: &mut PoolState,
    req: &PoolSelectRequest<'_>,
    now: Instant,
) -> PoolSelectionOutcome {
    let eligible: Vec<usize> = req
        .candidates
        .iter()
        .enumerate()
        .filter(|(_, a)| a.enabled && (!req.require_write || !a.read_only_lock))
        .filter(|(_, a)| !req.exclude_ids.contains(&a.id))
        .filter(|(_, a)| {
            let st = pool.health.get(&a.id);
            let is_dead = st.and_then(|s| s.dead_reason.as_ref()).is_some();
            let is_read_denied = !req.drive_id.is_empty()
                && st
                    .and_then(|s| s.read_denied_drives.get(req.drive_id))
                    .is_some_and(|&until| until > now);
            let is_write_denied = req.require_write
                && !req.drive_id.is_empty()
                && st
                    .and_then(|s| s.write_denied_drives.get(req.drive_id))
                    .is_some_and(|&until| until > now);
            !is_dead && !is_read_denied && !is_write_denied
        })
        .map(|(idx, _)| idx)
        .collect();

    if eligible.is_empty() {
        return PoolSelectionOutcome::Unavailable;
    }

    let healthy: Vec<usize> = eligible
        .iter()
        .copied()
        .filter(|&idx| {
            pool.health
                .get(&req.candidates[idx].id)
                .and_then(|s| s.cooldown_until)
                .map(|u| u <= now)
                .unwrap_or(true)
        })
        .collect();

    if healthy.is_empty() {
        let earliest_until = eligible
            .iter()
            .filter_map(|&idx| {
                pool.health
                    .get(&req.candidates[idx].id)
                    .and_then(|s| s.cooldown_until)
            })
            .min()
            .unwrap_or(now);
        return PoolSelectionOutcome::AllCooling { earliest_until };
    }

    let chosen_idx = match req.strategy {
        PoolScheduleStrategy::Failover => healthy[0],
        PoolScheduleStrategy::RoundRobin => {
            let cursor = pool.rr_cursors.entry(req.pool_key.to_string()).or_insert(0);
            let pos = *cursor % healthy.len();
            *cursor = (pos + 1) % healthy.len();
            healthy[pos]
        }
        PoolScheduleStrategy::LeastInflight => {
            let cursor = pool.rr_cursors.entry(req.pool_key.to_string()).or_insert(0);
            let start_off = *cursor % healthy.len();
            *cursor = (start_off + 1) % healthy.len();
            let mut best_idx = healthy[start_off];
            let mut best_score = (usize::MAX, u64::MAX);
            for i in 0..healthy.len() {
                let idx = healthy[(start_off + i) % healthy.len()];
                let st = pool.health.get(&req.candidates[idx].id);
                let inflight = st.map(|s| s.inflight).unwrap_or(0);
                let lat = st.map(|s| s.avg_latency_ms as u64).unwrap_or(0);
                let score = (inflight, lat);
                if score < best_score {
                    best_score = score;
                    best_idx = idx;
                }
            }
            best_idx
        }
    };

    PoolSelectionOutcome::Ready(chosen_idx)
}

pub(in crate::gdrive) fn format_all_cooling_error(remaining: Duration) -> anyhow::Error {
    anyhow!(
        "号池内所有可用账号均处于限流冷却中（预计 {} 秒后恢复，HTTP 429 rateLimitExceeded）",
        remaining.as_secs().max(1)
    )
}

impl GdrivePoolClient<'_> {
    /// Selects the best healthy account from `candidates` using the pool's scheduling strategy.
    /// Returns `None` when all eligible candidates are cooling down or unavailable.
    pub fn select_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<GoogleAccount> {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let outcome = {
            let mut pool = self.inner.pool.lock();
            select_candidate_index_locked(&mut pool, &req, now)
        };
        match outcome {
            PoolSelectionOutcome::Ready(idx) => Some(candidates[idx].clone()),
            PoolSelectionOutcome::AllCooling { .. } | PoolSelectionOutcome::Unavailable => None,
        }
    }

    /// Selects the best candidate index and increments its `inflight` counter in one lock
    /// acquisition without cloning `GoogleAccount` inside the critical section.
    pub(in crate::gdrive) fn select_and_begin_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> PoolBeginOutcome {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let idx = {
            let mut pool = self.inner.pool.lock();
            match select_candidate_index_locked(&mut pool, &req, now) {
                PoolSelectionOutcome::Ready(idx) => {
                    let st = pool.health.entry(candidates[idx].id.clone()).or_default();
                    st.inflight = st.inflight.saturating_add(1);
                    idx
                }
                PoolSelectionOutcome::AllCooling { earliest_until } => {
                    return PoolBeginOutcome::AllCooling { earliest_until };
                }
                PoolSelectionOutcome::Unavailable => return PoolBeginOutcome::Unavailable,
            }
        };
        let guard = AccountCallGuard {
            pool: self.inner.pool.clone(),
            clock_offset_ns: self.inner.clock_offset_ns.clone(),
            account_id: candidates[idx].id.clone(),
            started_at: Instant::now(),
            completed: false,
        };
        PoolBeginOutcome::Ready(idx, guard)
    }

    pub(in crate::gdrive) fn peek_pool_selection(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> PoolSelectionOutcome {
        let now = self.inner.now();
        let req = PoolSelectRequest {
            pool_key,
            strategy,
            candidates,
            drive_id,
            exclude_ids,
            require_write,
        };
        let mut pool = self.inner.pool.lock();
        select_candidate_index_locked(&mut pool, &req, now)
    }
}
