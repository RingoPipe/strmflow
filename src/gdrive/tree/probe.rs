use super::shard::{build_time_shards, TimeShard};
use super::{GdriveTreeClient, ShardedPullConfig};
use crate::gdrive::pool::{
    format_all_cooling_error, PoolBeginOutcome, MAX_RATE_LIMIT_FAILOVER_HITS,
};
use crate::gdrive::{classify_drive_scoped_error, classify_error, PoolErrorKind, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{anyhow, Result};
use std::collections::HashSet;

impl GdriveTreeClient<'_> {
    /// Captures `startPageToken` via a healthy carrier account, preferring the active pool with failover
    /// so an expired primary OAuth token never blocks a drive backed by healthy SA pool accounts.
    pub(super) async fn probe_start_page_token_pooled(
        &self,
        primary_acc: &GoogleAccount,
        active_pool: &[GoogleAccount],
        config: &ShardedPullConfig,
    ) -> Result<Option<(String, GoogleAccount)>> {
        let mut tried_probe_ids = HashSet::new();
        let mut last_probe_err: Option<anyhow::Error> = None;
        let mut rate_limit_hits = 0usize;
        let mut cooldown_waits = 0usize;
        let mut attempts = 0usize;
        let mut hit_all_cooling = false;
        let max_probe_attempts = active_pool.len().clamp(1, 8);
        let abort_ctx = RequestAbortCtx::from_control(config.control.as_deref());

        while attempts < max_probe_attempts {
            if abort_ctx.check_aborted().is_some() {
                return Ok(None);
            }
            let (idx, call_guard) = match self.hub.pool().select_and_begin_from_pool(
                &config.pool_key,
                config.strategy,
                active_pool,
                &config.drive_id,
                &tried_probe_ids,
                false,
            ) {
                PoolBeginOutcome::Ready(idx, call_guard) => (idx, call_guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    let remaining = earliest_until.saturating_duration_since(self.hub.inner.now());
                    if cooldown_waits == 0 && remaining <= self.hub.inner.max_pool_cooldown_wait() {
                        cooldown_waits += 1;
                        if abort_ctx.sleep_interruptible(remaining).await.is_some() {
                            return Ok(None);
                        }
                        continue;
                    }
                    hit_all_cooling = true;
                    if last_probe_err.is_none() {
                        last_probe_err = Some(format_all_cooling_error(remaining));
                    }
                    break;
                }
                PoolBeginOutcome::Unavailable => break,
            };
            attempts += 1;
            let cand = &active_pool[idx];
            tried_probe_ids.insert(cand.id.clone());
            match self
                .hub
                .inner
                .drive()
                .get_start_page_token(cand, &config.drive_id, config.is_team_drive)
                .await
            {
                Ok(tok) => {
                    call_guard.mark_success();
                    return Ok(Some((tok, cand.clone())));
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = classify_drive_scoped_error(&msg);
                    call_guard.mark_error();
                    self.hub.pool().record_pool_error(
                        &cand.id,
                        &config.drive_id,
                        kind,
                        config.cooldown_base_secs,
                        &msg,
                    );
                    last_probe_err = Some(e);
                    if kind == PoolErrorKind::RateLimited {
                        rate_limit_hits += 1;
                        if rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS {
                            break;
                        }
                    }
                }
            }
        }

        if !hit_all_cooling
            && rate_limit_hits < MAX_RATE_LIMIT_FAILOVER_HITS
            && !tried_probe_ids.contains(&primary_acc.id)
            && !self.hub.pool().is_account_cooling(&primary_acc.id)
        {
            let tok = self
                .hub
                .inner
                .drive()
                .get_start_page_token(primary_acc, &config.drive_id, config.is_team_drive)
                .await?;
            return Ok(Some((tok, primary_acc.clone())));
        }
        Err(last_probe_err.unwrap_or_else(|| {
            anyhow!("号池内暂无可用账号获取 startPageToken，请检查账号授权状态")
        }))
    }

    pub(super) async fn init_sharded_pull_shards(
        &self,
        probe_acc: &GoogleAccount,
        config: &ShardedPullConfig,
        effective_initial: usize,
    ) -> Result<Option<(i64, Vec<TimeShard>)>> {
        let drive_id = config.drive_id.as_str();
        let is_team_drive = config.is_team_drive;
        let calibrate = config.plan.calibrate;
        let cooldown_base_secs = config.cooldown_base_secs;
        let control = config.control.as_deref();

        let min_ts = match self
            .probe_drive_modified_time(probe_acc, drive_id, is_team_drive, true, control)
            .await
        {
            Ok(Some(ts)) => ts,
            Ok(None) => return Ok(None),
            Err(e) => {
                let msg = e.to_string();
                if classify_error(&msg) == PoolErrorKind::RateLimited {
                    self.hub.pool().record_pool_error(
                        &probe_acc.id,
                        drive_id,
                        PoolErrorKind::RateLimited,
                        cooldown_base_secs,
                        &msg,
                    );
                    return Err(e);
                }
                return Ok(None);
            }
        };
        let max_ts = match self
            .probe_drive_modified_time(probe_acc, drive_id, is_team_drive, false, control)
            .await
        {
            Ok(Some(ts)) => ts,
            Ok(None) => return Ok(None),
            Err(e) => {
                let msg = e.to_string();
                if classify_error(&msg) == PoolErrorKind::RateLimited {
                    self.hub.pool().record_pool_error(
                        &probe_acc.id,
                        drive_id,
                        PoolErrorKind::RateLimited,
                        cooldown_base_secs,
                        &msg,
                    );
                    return Err(e);
                }
                return Ok(None);
            }
        };
        let init_shard_count = if calibrate {
            effective_initial.saturating_mul(3).clamp(6, 64)
        } else {
            effective_initial.saturating_mul(2).clamp(2, 512)
        };
        let shards = build_time_shards(min_ts, max_ts, init_shard_count);
        if shards.len() <= 1 {
            return Ok(None);
        }
        Ok(Some((min_ts, shards)))
    }
}
