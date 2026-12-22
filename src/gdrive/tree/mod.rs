mod runtime;
mod shard;

pub(in crate::gdrive) use runtime::ShardedPullRuntime;
pub use shard::{
    build_time_shards, split_time_shard_remaining, PooledPullPlan, PooledPullResult, TimeShard,
};
#[cfg(test)]
pub(in crate::gdrive) use shard::{ShardExecCtx, ShardPullOutcome};

use super::pool::{PoolBeginOutcome, MAX_RATE_LIMIT_FAILOVER_HITS};
use super::{
    count_distinct_projects, hard_tree_stream_cap, recommended_tree_stream_cap,
    ControlledJsonOutcome, GoogleDriveHub, PoolErrorKind, RampUpCalibrator, RequestAbortCtx,
};
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

/// Zero-cost borrowed client for full-drive tree pulling and sharded/calibrated tree traversal.
#[derive(Clone, Copy)]
pub struct GdriveTreeClient<'a> {
    pub(in crate::gdrive) hub: &'a GoogleDriveHub,
}

/// Configuration for a sharded pooled full-tree pull.
#[derive(Clone)]
pub struct ShardedPullConfig {
    pub pool_key: String,
    pub drive_id: String,
    pub is_team_drive: bool,
    pub strategy: PoolScheduleStrategy,
    pub plan: PooledPullPlan,
    pub cooldown_base_secs: u64,
    pub control: Option<Arc<crate::job_control::JobControl>>,
}

/// Progress and calibration log callbacks for a sharded pooled full-tree pull.
pub struct ShardedPullCallbacks<F, L> {
    pub on_progress: F,
    pub on_calibration_log: L,
}

/// Returns the empirical sweet-spot stream cap for a warm drive with `known_nodes > 0`.
/// Cold drives (`known_nodes <= 0`) return `None` so full carrier stream cap is used.
/// Empirically calibrated from Group D end-to-end pulls across 16k / 44k / 415k drives.
pub fn recommended_workers_for_nodes(known_nodes: i64) -> Option<usize> {
    if known_nodes <= 0 {
        return None;
    }
    let n = known_nodes as usize;
    let cap = match n {
        1..=19_999 => 8,
        20_000..=99_999 => n.div_ceil(3_000).clamp(12, 32),
        100_000..=299_999 => n.div_ceil(5_000).clamp(32, 64),
        300_000..=599_999 => 120,
        600_000..=1_199_999 => 160,
        _ => 200,
    };
    Some(cap)
}

impl GdriveTreeClient<'_> {
    #[doc(hidden)]
    pub fn set_calibration_interval(&self, interval: std::time::Duration) {
        *self.hub.inner.calibration_interval.write() =
            interval.max(super::MIN_CALIBRATION_INTERVAL);
    }

    pub fn calibration_interval(&self) -> std::time::Duration {
        *self.hub.inner.calibration_interval.read()
    }

    /// Returns `Ok(None)` when cancelled by user (caller leaves existing SQLite tree untouched).
    pub async fn pull_full_drive_tree_controlled<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::job_control::JobControl>,
        mut on_progress: F,
    ) -> Result<Option<(String, Vec<CloudNode>)>>
    where
        F: FnMut(usize, usize),
    {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }
        let start_token = self
            .hub
            .inner
            .drive()
            .get_start_page_token(acc, drive_id, is_team_drive)
            .await?;
        let mut nodes = Vec::new();
        let mut page_token = String::new();
        let mut page_num = 0usize;

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(None);
                }
            }
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", "trashed = false".to_string()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }

            let files_url = self.hub.inner.drive_v3_url("/files");
            let val = match self
                .hub
                .inner
                .get_json_with_retry_controlled(
                    acc,
                    &files_url,
                    &q,
                    Some(RequestAbortCtx::from_control(control)),
                )
                .await
            {
                Ok(ControlledJsonOutcome::Value(v)) => v,
                Ok(ControlledJsonOutcome::Aborted(_)) => return Ok(None),
                Err(e) => {
                    let es = e.to_string();
                    if page_num > 0
                        && (es.contains("HTTP 400")
                            || es.contains("pageToken")
                            || es.contains("Invalid Value"))
                    {
                        bail!("分页游标已过期（暂停时间过长），请重新点击全量拉取: {}", es);
                    }
                    return Err(e);
                }
            };
            page_num += 1;
            super::drive::check_incomplete_search(&val, "单流全量拉树", page_num)?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = super::drive::parse_file_json(f, drive_id) {
                        nodes.push(node);
                    }
                }
            }
            on_progress(page_num, nodes.len());
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
            if self
                .hub
                .inner
                .sleep_list_delay(Some(RequestAbortCtx::from_control(control)))
                .await
                .is_some()
            {
                return Ok(None);
            }
        }
        if control.map(|c| c.is_cancelled()).unwrap_or(false) {
            return Ok(None);
        }
        Ok(Some((start_token, nodes)))
    }

    /// Stream-oriented concurrent time-sharded full-tree pull.
    /// Decouples stream count from carrier size: even a single-account Shared Drive carrier
    /// can execute multi-stream sharded pulls (recommended cap 16 streams, override up to 36),
    /// while multi-account pools scale cleanly up to `min(N*8, P*200, 512)` streams.
    pub async fn pull_full_drive_tree_pooled<F, L>(
        &self,
        primary_acc: &GoogleAccount,
        pool_accounts: &[GoogleAccount],
        config: ShardedPullConfig,
        callbacks: ShardedPullCallbacks<F, L>,
    ) -> Result<Option<PooledPullResult>>
    where
        F: Fn(usize, usize, usize, bool) + Send + Sync + 'static,
        L: Fn(String) + Send + Sync + 'static,
    {
        let active_pool: Vec<GoogleAccount> = pool_accounts
            .iter()
            .filter(|a| a.enabled)
            .cloned()
            .collect();
        let n_accounts = active_pool.len();
        let n_projects = count_distinct_projects(&active_pool);
        let stream_cap = if config.plan.max_streams > 0 {
            config
                .plan
                .max_streams
                .clamp(1, hard_tree_stream_cap(n_accounts))
        } else {
            recommended_tree_stream_cap(n_accounts, n_projects)
        };
        let effective_initial = if config.plan.calibrate {
            config.plan.fixed_workers.max(2).min(stream_cap).max(1)
        } else {
            config.plan.fixed_workers.max(1).min(stream_cap)
        };

        // Fallback to single stream only for personal My Drive, empty pool, or explicit 1-stream manual mode
        if active_pool.is_empty()
            || (!config.plan.calibrate && effective_initial <= 1)
            || !config.is_team_drive
            || config.drive_id == "root"
        {
            let acc = active_pool.first().unwrap_or(primary_acc);
            return self
                .pull_single_stream_fallback(
                    acc,
                    &config.drive_id,
                    config.is_team_drive,
                    config.control.as_deref(),
                    config.plan.calibrate,
                    callbacks.on_progress,
                )
                .await;
        }

        if let Some(ref ctrl) = config.control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }

        let Some((start_token, probe_acc)) = self
            .probe_start_page_token_pooled(primary_acc, &active_pool, &config)
            .await?
        else {
            return Ok(None);
        };

        let Some((lo, shards)) = self
            .init_sharded_pull_shards(
                &probe_acc,
                &config.drive_id,
                config.is_team_drive,
                config.plan.calibrate,
                effective_initial,
                config.cooldown_base_secs,
            )
            .await?
        else {
            return self
                .pull_single_stream_fallback(
                    &probe_acc,
                    &config.drive_id,
                    config.is_team_drive,
                    config.control.as_deref(),
                    config.plan.calibrate,
                    callbacks.on_progress,
                )
                .await;
        };

        let calibrate = config.plan.calibrate;
        let runtime = Arc::new(ShardedPullRuntime::new(
            self.hub.clone(),
            active_pool,
            shards,
            effective_initial,
            lo,
            config,
            ShardedPullCallbacks {
                on_progress: Arc::new(callbacks.on_progress),
                on_calibration_log: Arc::new(callbacks.on_calibration_log),
            },
        ));

        let pull_started = Instant::now();
        for idx in 0..effective_initial {
            runtime.spawn_worker(idx);
        }

        let calibrator_state = Arc::new(Mutex::new(RampUpCalibrator::new_with_start(
            effective_initial,
            stream_cap,
        )));
        let supervisor_handle = if calibrate && stream_cap > effective_initial {
            Some(runtime.spawn_calibration_supervisor(calibrator_state.clone(), effective_initial))
        } else {
            None
        };

        runtime.drain_workers(supervisor_handle).await;
        runtime.finalize_pull_result(start_token, &calibrator_state, calibrate, pull_started)
    }

    async fn pull_single_stream_fallback<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::job_control::JobControl>,
        calibrate: bool,
        on_progress: F,
    ) -> Result<Option<PooledPullResult>>
    where
        F: Fn(usize, usize, usize, bool) + Send + Sync + 'static,
    {
        let res = self
            .pull_full_drive_tree_controlled(acc, drive_id, is_team_drive, control, |p, n| {
                on_progress(p, n, 1, false);
            })
            .await?;
        Ok(res.map(|(tok, nodes)| PooledPullResult {
            start_token: tok,
            nodes,
            used_workers: 1,
            calibrated_workers: if calibrate { Some(1) } else { None },
            calibration_finalized: true,
        }))
    }

    /// Captures `startPageToken` via a healthy carrier account, preferring the active pool with failover
    /// so an expired primary OAuth token never blocks a drive backed by healthy SA pool accounts.
    async fn probe_start_page_token_pooled(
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
                    let remaining = earliest_until.saturating_duration_since(Instant::now());
                    if cooldown_waits == 0 && remaining <= self.hub.inner.max_pool_cooldown_wait() {
                        cooldown_waits += 1;
                        if abort_ctx
                            .sleep_until_interruptible(earliest_until)
                            .await
                            .is_some()
                        {
                            return Ok(None);
                        }
                        continue;
                    }
                    hit_all_cooling = true;
                    if last_probe_err.is_none() {
                        last_probe_err = Some(super::pool::format_all_cooling_error(remaining));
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
                    let kind = super::classify_drive_scoped_error(&msg);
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

    async fn init_sharded_pull_shards(
        &self,
        probe_acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        calibrate: bool,
        effective_initial: usize,
        cooldown_base_secs: u64,
    ) -> Result<Option<(i64, Vec<TimeShard>)>> {
        let min_ts = match self
            .probe_drive_modified_time(probe_acc, drive_id, is_team_drive, true)
            .await
        {
            Ok(Some(ts)) => ts,
            Ok(None) => return Ok(None),
            Err(e) => {
                let msg = e.to_string();
                if super::classify_error(&msg) == PoolErrorKind::RateLimited {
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
            .probe_drive_modified_time(probe_acc, drive_id, is_team_drive, false)
            .await
        {
            Ok(Some(ts)) => ts,
            Ok(None) => return Ok(None),
            Err(e) => {
                let msg = e.to_string();
                if super::classify_error(&msg) == PoolErrorKind::RateLimited {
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
            (effective_initial * 3).clamp(6, 64)
        } else {
            (effective_initial * 2).clamp(2, 512)
        };
        let shards = build_time_shards(min_ts, max_ts, init_shard_count);
        if shards.len() <= 1 {
            return Ok(None);
        }
        Ok(Some((min_ts, shards)))
    }
}
