use super::ShardedPullRuntime;
use crate::gdrive::pool::{
    format_all_cooling_error, PoolBeginOutcome, PoolSelectionOutcome, MAX_RATE_LIMIT_FAILOVER_HITS,
};
use crate::gdrive::tree::shard::{ShardExecCtx, ShardPullOutcome, ShardSplitCtx, TimeShard};
use crate::gdrive::{classify_drive_scoped_error, AbortReason, PoolErrorKind, RequestAbortCtx};
use anyhow::anyhow;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

const MAX_SHARD_REQUEUES: u8 = 3;

impl ShardedPullRuntime {
    /// Executes one shard with account-pool failover. Returns `true` to keep processing shards,
    /// or `false` if the worker should exit (cancellation, peer abort, or shard failure).
    pub(super) async fn execute_shard_with_failover(
        &self,
        shard: &TimeShard,
        split_ctx: &ShardSplitCtx,
        shard_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> bool {
        let mut tried = HashSet::new();
        let max_try = self.pool_accounts.len().clamp(1, 5);
        let mut attempts = 0usize;
        let mut cooldown_waits = 0usize;
        let mut rate_limit_hits = 0usize;
        let mut last_kind: Option<PoolErrorKind> = None;
        let mut last_e = anyhow!("号池内无可用账号");
        let abort_ctx = RequestAbortCtx::new(
            self.control.as_deref(),
            Some(self.done_flag.as_ref()),
            Some(self.done_notify.as_ref()),
        );

        while attempts < max_try {
            if let Some(ref c) = self.control {
                if c.wait_if_paused_or_cancelled().await {
                    self.signal_cancelled();
                    return false;
                }
            }
            if self.is_stopping() {
                return false;
            }
            let (idx, call_guard) = match self.hub.pool().select_and_begin_from_pool(
                &self.pool_key,
                self.strategy,
                &self.pool_accounts,
                &self.drive_id,
                &tried,
                false,
            ) {
                PoolBeginOutcome::Ready(idx, call_guard) => (idx, call_guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    let remaining = earliest_until.saturating_duration_since(self.hub.inner.now());
                    if cooldown_waits == 0 && remaining <= self.hub.inner.max_pool_cooldown_wait() {
                        cooldown_waits += 1;
                        if let Some(reason) = abort_ctx.sleep_interruptible(remaining).await {
                            if reason == AbortReason::UserCancelled {
                                self.signal_cancelled();
                            }
                            return false;
                        }
                        continue;
                    }
                    if attempts == 0 {
                        last_e = format_all_cooling_error(remaining);
                        last_kind = Some(PoolErrorKind::RateLimited);
                    }
                    break;
                }
                PoolBeginOutcome::Unavailable => break,
            };
            attempts += 1;
            let acc = &self.pool_accounts[idx];
            tried.insert(acc.id.clone());
            let exec_ctx = ShardExecCtx {
                abort_ctx: RequestAbortCtx::new(
                    self.control.as_deref(),
                    Some(self.done_flag.as_ref()),
                    Some(self.done_notify.as_ref()),
                ),
                pages_counter: &self.pages_counter,
                nodes_counter: &self.nodes_counter,
                split_ctx: Some(split_ctx),
                on_progress: shard_progress,
            };
            let res = self
                .hub
                .tree()
                .pull_single_time_shard(acc, &self.drive_id, self.is_team_drive, shard, &exec_ctx)
                .await;

            match res {
                Ok(ShardPullOutcome::Completed(batch, split_subs)) => {
                    call_guard.mark_success();
                    self.merge_shard_results(batch, split_subs);
                    return true;
                }
                Ok(ShardPullOutcome::Cancelled) => {
                    call_guard.mark_success();
                    self.signal_cancelled();
                    return false;
                }
                Ok(ShardPullOutcome::PeerAborted) => {
                    drop(call_guard);
                    return false;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = classify_drive_scoped_error(&msg);
                    last_kind = Some(kind);
                    if kind == PoolErrorKind::RateLimited {
                        self.rate_limit_counter.fetch_add(1, Ordering::Relaxed);
                        rate_limit_hits += 1;
                    }
                    call_guard.mark_error();
                    self.hub.pool().record_pool_error(
                        &acc.id,
                        &self.drive_id,
                        kind,
                        self.cooldown_base_secs,
                        &msg,
                    );
                    last_e = e;
                    if kind == PoolErrorKind::Fatal
                        || rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS
                    {
                        break;
                    }
                }
            }
        }

        if let Some(keep_running) = self
            .try_requeue_shard_after_wait(shard, last_kind, &abort_ctx)
            .await
        {
            return keep_running;
        }

        let mut slot = self.first_err.lock();
        if slot.is_none() {
            *slot = Some(last_e);
        }
        drop(slot);
        self.signal_done();
        false
    }

    async fn try_requeue_shard_after_wait(
        &self,
        shard: &TimeShard,
        last_kind: Option<PoolErrorKind>,
        abort_ctx: &RequestAbortCtx<'_>,
    ) -> Option<bool> {
        if shard.retry_count >= MAX_SHARD_REQUEUES
            || self.is_stopping()
            || !matches!(
                last_kind,
                Some(PoolErrorKind::RateLimited | PoolErrorKind::Transient)
            )
        {
            return None;
        }
        let empty = HashSet::new();
        match self.hub.pool().peek_pool_selection(
            &self.pool_key,
            self.strategy,
            &self.pool_accounts,
            &self.drive_id,
            &empty,
            false,
        ) {
            PoolSelectionOutcome::AllCooling { earliest_until } => {
                let remaining = earliest_until.saturating_duration_since(self.hub.inner.now());
                if remaining > self.hub.inner.max_pool_cooldown_wait() {
                    return None;
                }
                if let Some(reason) = abort_ctx.sleep_interruptible(remaining).await {
                    if reason == AbortReason::UserCancelled {
                        self.signal_cancelled();
                    }
                    return Some(false);
                }
            }
            PoolSelectionOutcome::Unavailable => return None,
            PoolSelectionOutcome::Ready(_) => {
                let backoff = self
                    .hub
                    .inner
                    .compute_backoff_duration(500 * (u64::from(shard.retry_count) + 1));
                if let Some(reason) = abort_ctx.sleep_interruptible(backoff).await {
                    if reason == AbortReason::UserCancelled {
                        self.signal_cancelled();
                    }
                    return Some(false);
                }
            }
        }
        if self.is_stopping() {
            return Some(false);
        }
        let mut requeued = shard.clone();
        requeued.retry_count = requeued.retry_count.saturating_add(1);
        self.queue.lock().push_back(requeued);
        self.notify.notify_waiters();
        Some(true)
    }
}
