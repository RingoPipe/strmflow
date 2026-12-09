use super::{
    count_distinct_projects, hard_tree_stream_cap, recommended_tree_stream_cap, AbortReason,
    ControlledJsonOutcome, GoogleDriveHub, PoolErrorKind, RampDecision, RampUpCalibrator,
    RequestAbortCtx,
};
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) enum ShardPullOutcome {
    Completed(Vec<CloudNode>, Option<Vec<TimeShard>>),
    Cancelled,
    PeerAborted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeShard {
    pub start_ts: Option<i64>,
    pub end_ts: Option<i64>,
    pub start_iso: Option<String>,
    pub end_iso: Option<String>,
    pub depth: u8,
}

impl TimeShard {
    fn fmt_ts(ts: i64) -> String {
        DateTime::from_timestamp(ts, 0)
            .unwrap_or_else(Utc::now)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    pub fn new(start_ts: Option<i64>, end_ts: Option<i64>, depth: u8) -> Self {
        Self {
            start_ts,
            end_ts,
            start_iso: start_ts.map(Self::fmt_ts),
            end_iso: end_ts.map(Self::fmt_ts),
            depth,
        }
    }
}

pub(super) struct ShardSplitCtx {
    queue: Arc<Mutex<VecDeque<TimeShard>>>,
    active_workers: Arc<AtomicUsize>,
    target_workers: Arc<AtomicUsize>,
    lo_hint: i64,
}


#[derive(Debug, Clone)]
pub struct PooledPullPlan {
    /// Target stream count when `calibrate == false`, or starting stream count when `calibrate == true`.
    pub fixed_workers: usize,
    /// Effective upper bound on concurrent tree-list streams (0 = auto recommended cap by carrier size & projects).
    pub max_streams: usize,
    /// When true, starts at `fixed_workers` and ramps up dynamically up to `max_streams` to find and lock the sweet spot.
    pub calibrate: bool,
}

#[derive(Debug, Clone)]
pub struct PooledPullResult {
    pub start_token: String,
    pub nodes: Vec<CloudNode>,
    pub used_workers: usize,
    /// Populated when `calibrate == true` so caller can persist the value on the drive.
    pub calibrated_workers: Option<usize>,
    /// True when calibration hit plateau / rate-limit / cap / fast-drive stop (finalized);
    /// false when drive finished mid-ramp (>8.5s) and can optionally continue from `calibrated_workers`.
    pub calibration_finalized: bool,
}

struct ActiveWorkerGuard(Arc<AtomicUsize>, Arc<tokio::sync::Notify>);
impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.notify_waiters();
    }
}

impl GoogleDriveHub {
    /// Returns `Ok(None)` when cancelled by user (caller leaves existing SQLite tree untouched).
    pub async fn pull_full_drive_tree_controlled<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::engine::JobControl>,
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

            let val = match self
                .get_json_with_retry_controlled(
                    acc,
                    "https://www.googleapis.com/drive/v3/files",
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
            Self::check_incomplete_search(&val, "单流全量拉树", page_num)?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = Self::parse_file_json(f, drive_id) {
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
        }
        if control.map(|c| c.is_cancelled()).unwrap_or(false) {
            return Ok(None);
        }
        Ok(Some((start_token, nodes)))
    }


    /// covering `(-inf, t1), [t1, t2), ..., [t_{k-1}, +inf)`.
    pub fn build_time_shards(min_ts: i64, max_ts: i64, shard_count: usize) -> Vec<TimeShard> {
        let k = shard_count.clamp(1, 512);
        if k <= 1 || max_ts <= min_ts + 60 {
            return vec![TimeShard::new(None, None, 0)];
        }
        let span = max_ts - min_ts;
        let mut boundaries: Vec<i64> = Vec::new();
        for i in 1..k {
            let t = min_ts + (span * i as i64) / (k as i64);
            if boundaries.last().copied() != Some(t) && t > min_ts && t < max_ts {
                boundaries.push(t);
            }
        }
        if boundaries.is_empty() {
            return vec![TimeShard::new(None, None, 0)];
        }
        let mut shards = Vec::with_capacity(boundaries.len() + 1);
        shards.push(TimeShard::new(None, Some(boundaries[0]), 0));
        for w in boundaries.windows(2) {
            shards.push(TimeShard::new(Some(w[0]), Some(w[1]), 0));
        }
        shards.push(TimeShard::new(Some(*boundaries.last().unwrap()), None, 0));
        shards
    }

    /// Splits the unpulled lower portion `[shard.start_ts, cursor_ts + 1)` of a hot shard into
    /// `pieces` half-open sub-shards (returned newest-first) when idle workers are waiting.
    /// Requires strict upper-bound shrinkage (`cursor_ts + 1 < shard.end_ts`) and max depth `16`
    /// so repeated splits are provably finite and lossless.
    pub fn split_time_shard_remaining(
        shard: &TimeShard,
        lo_hint: i64,
        cursor_ts: i64,
        pieces: usize,
    ) -> Option<Vec<TimeShard>> {
        if shard.depth >= 16 {
            return None;
        }
        let floor_ts = shard.start_ts.unwrap_or(lo_hint);
        let ceil_ts = cursor_ts.saturating_add(1);
        if let Some(orig_end) = shard.end_ts {
            if ceil_ts >= orig_end {
                return None;
            }
        }
        if ceil_ts <= floor_ts.saturating_add(120) {
            return None;
        }
        let k = pieces.clamp(2, 8);
        let span = ceil_ts - floor_ts;
        let mut boundaries: Vec<i64> = Vec::new();
        for i in 1..k {
            let t = floor_ts + (span * i as i64) / (k as i64);
            if boundaries.last().copied() != Some(t) && t > floor_ts && t < ceil_ts {
                boundaries.push(t);
            }
        }
        if boundaries.is_empty() {
            return None;
        }
        let next_depth = shard.depth.saturating_add(1);
        let mut sub_shards = Vec::with_capacity(boundaries.len() + 1);
        sub_shards.push(TimeShard::new(shard.start_ts, Some(boundaries[0]), next_depth));
        for w in boundaries.windows(2) {
            sub_shards.push(TimeShard::new(Some(w[0]), Some(w[1]), next_depth));
        }
        sub_shards.push(TimeShard::new(
            Some(*boundaries.last().unwrap()),
            Some(ceil_ts),
            next_depth,
        ));
        // Return newest-first so idle workers immediately chew into dense recent ranges
        sub_shards.reverse();
        Some(sub_shards)
    }

    async fn probe_drive_modified_time(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        ascending: bool,
    ) -> Result<Option<i64>> {
        let mut q = vec![
            ("pageSize", "1".to_string()),
            ("q", "trashed = false".to_string()),
            (
                "orderBy",
                if ascending {
                    "modifiedTime asc".to_string()
                } else {
                    "modifiedTime desc".to_string()
                },
            ),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
            ("fields", "files(modifiedTime)".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("corpora", "drive".to_string()));
            q.push(("driveId", drive_id.to_string()));
        } else {
            q.push(("corpora", "user".to_string()));
        }
        let val = self
            .get_json_with_retry(acc, "https://www.googleapis.com/drive/v3/files", &q)
            .await?;
        let ts = val
            .get("files")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|f| f.get("modifiedTime"))
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp());
        Ok(ts)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pull_single_time_shard(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::engine::JobControl>,
        done_flag: Option<&AtomicBool>,
        done_notify: Option<&tokio::sync::Notify>,
        pages_counter: &AtomicUsize,
        nodes_counter: &AtomicUsize,
        split_ctx: Option<&ShardSplitCtx>,
        on_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<ShardPullOutcome> {
        let want_ordered_split = split_ctx.is_some();
        match self
            .pull_single_time_shard_pass(
                acc,
                drive_id,
                is_team_drive,
                shard,
                control,
                done_flag,
                done_notify,
                pages_counter,
                nodes_counter,
                if want_ordered_split { split_ctx } else { None },
                want_ordered_split,
                on_progress,
            )
            .await
        {
            Ok(res) => Ok(res),
            Err(e) if want_ordered_split && e.to_string().contains("incompleteSearch=true") => {
                // Retry this shard once without `orderBy` (and without mid-shard bisection) so
                // large shared drives where Google index degrades on sorted queries can still
                // complete losslessly. If unordered pull also returns incompleteSearch, fail hard.
                self.pull_single_time_shard_pass(
                    acc,
                    drive_id,
                    is_team_drive,
                    shard,
                    control,
                    done_flag,
                    done_notify,
                    pages_counter,
                    nodes_counter,
                    None,
                    false,
                    on_progress,
                )
                .await
            }
            Err(e) => Err(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn pull_single_time_shard_pass(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::engine::JobControl>,
        done_flag: Option<&AtomicBool>,
        done_notify: Option<&tokio::sync::Notify>,
        pages_counter: &AtomicUsize,
        nodes_counter: &AtomicUsize,
        split_ctx: Option<&ShardSplitCtx>,
        use_order_by_desc: bool,
        on_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<ShardPullOutcome> {
        let mut q_expr = "trashed = false".to_string();
        if let Some(ref s) = shard.start_iso {
            q_expr.push_str(&format!(" and modifiedTime >= '{}'", s));
        }
        if let Some(ref e) = shard.end_iso {
            q_expr.push_str(&format!(" and modifiedTime < '{}'", e));
        }
        let mut out = Vec::new();
        let mut page_token = String::new();
        let mut pages_in_shard = 0usize;
        let mut is_monotonic_desc = use_order_by_desc;
        let mut prev_mtime: Option<i64> = None;
        let mut min_seen_ts: Option<i64> = None;

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(ShardPullOutcome::Cancelled);
                }
            }
            if done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
                return Ok(ShardPullOutcome::PeerAborted);
            }
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", q_expr.clone()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if use_order_by_desc {
                q.push(("orderBy", "modifiedTime desc".to_string()));
            }
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }
            let abort_ctx = RequestAbortCtx::new(control, done_flag, done_notify);
            let val = match self
                .get_json_with_retry_controlled(
                    acc,
                    "https://www.googleapis.com/drive/v3/files",
                    &q,
                    Some(abort_ctx),
                )
                .await?
            {
                ControlledJsonOutcome::Value(v) => v,
                ControlledJsonOutcome::Aborted(AbortReason::UserCancelled) => {
                    return Ok(ShardPullOutcome::Cancelled);
                }
                ControlledJsonOutcome::Aborted(AbortReason::PeerAborted) => {
                    return Ok(ShardPullOutcome::PeerAborted);
                }
            };
            pages_in_shard += 1;
            Self::check_incomplete_search(&val, "分片全量拉树", pages_in_shard)?;
            let mut added = 0usize;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = Self::parse_file_json(f, drive_id) {
                        if node.modified_time > 0 {
                            if let Some(prev) = prev_mtime {
                                if node.modified_time > prev + 1 {
                                    is_monotonic_desc = false;
                                }
                            }
                            prev_mtime = Some(node.modified_time);
                            min_seen_ts = Some(
                                min_seen_ts.map_or(node.modified_time, |m| m.min(node.modified_time)),
                            );
                        }
                        out.push(node);
                        added += 1;
                    }
                }
            }
            let p_now = pages_counter.fetch_add(1, Ordering::Relaxed) + 1;
            let n_now = nodes_counter.fetch_add(added, Ordering::Relaxed) + added;
            on_progress(p_now, n_now);

            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }

            // Dynamic work-stealing split: ONLY allowed when explicitly ordered by `modifiedTime desc`
            // and observed strictly descending across >= 3 pages, guaranteeing all unpulled items
            // strictly fall within `[start_ts, cursor_ts + 1)`.
            if use_order_by_desc && pages_in_shard >= 3 && is_monotonic_desc {
                if let (Some(ctx), Some(cursor_ts)) = (split_ctx, min_seen_ts) {
                    let target = ctx.target_workers.load(Ordering::SeqCst);
                    let active = ctx.active_workers.load(Ordering::SeqCst);
                    if active < target && ctx.queue.lock().is_empty() {
                        let idle = target.saturating_sub(active);
                        let pieces = (idle + 1).clamp(2, 8);
                        if let Some(sub_shards) =
                            Self::split_time_shard_remaining(shard, ctx.lo_hint, cursor_ts, pieces)
                        {
                            return Ok(ShardPullOutcome::Completed(out, Some(sub_shards)));
                        }
                    }
                }
            }
        }
        Ok(ShardPullOutcome::Completed(out, None))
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

    /// Stream-oriented concurrent time-sharded full-tree pull!
    /// Decouples stream count from carrier size: even a single-account Shared Drive carrier
    /// can execute multi-stream sharded pulls (recommended cap 16 streams, override up to 36),
    /// while multi-account pools scale cleanly up to `min(N*8, P*200, 512)` streams.
    pub async fn pull_full_drive_tree_pooled<F, L>(
        &self,
        primary_acc: &GoogleAccount,
        pool_accounts: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        plan: PooledPullPlan,
        cooldown_base_secs: u64,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<Arc<crate::engine::JobControl>>,
        on_progress: F,
        on_calibration_log: L,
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
        let stream_cap = if plan.max_streams > 0 {
            plan.max_streams.clamp(1, hard_tree_stream_cap(n_accounts))
        } else {
            recommended_tree_stream_cap(n_accounts, n_projects)
        };

        let effective_initial = if plan.calibrate {
            plan.fixed_workers.max(2).min(stream_cap).max(1)
        } else {
            plan.fixed_workers.max(1).min(stream_cap)
        };

        // Fallback to single stream only for personal My Drive, empty pool, or explicit 1-stream manual mode
        if active_pool.is_empty()
            || (!plan.calibrate && effective_initial <= 1)
            || !is_team_drive
            || drive_id == "root"
        {
            let acc = active_pool.first().unwrap_or(primary_acc);
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(acc, drive_id, is_team_drive, ctrl_ref, |p, n| {
                    on_progress(p, n, 1, false);
                })
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        }

        if let Some(ref ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }

        // Capture startPageToken via healthy carrier account (preferring active pool with failover so
        // an expired primary OAuth token never blocks a drive backed by healthy SA pool accounts).
        let mut tried_probe_ids = HashSet::new();
        let mut start_token_opt: Option<(String, GoogleAccount)> = None;
        let mut last_probe_err: Option<anyhow::Error> = None;
        let max_probe_attempts = active_pool.len().clamp(1, 8);
        for _ in 0..max_probe_attempts {
            let Some(cand) = self.select_from_pool(
                pool_key,
                strategy,
                &active_pool,
                drive_id,
                &tried_probe_ids,
                false,
            ) else {
                break;
            };
            tried_probe_ids.insert(cand.id.clone());
            let call_guard = self.begin_account_call(&cand.id);
            match self
                .get_start_page_token(&cand, drive_id, is_team_drive)
                .await
            {
                Ok(tok) => {
                    call_guard.mark_success();
                    start_token_opt = Some((tok, cand));
                    break;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = Self::classify_error(&msg);
                    call_guard.mark_error();
                    self.record_pool_error(&cand.id, drive_id, kind, cooldown_base_secs, &msg);
                    last_probe_err = Some(e);
                }
            }
        }
        let (start_token, probe_acc) = match start_token_opt {
            Some(pair) => pair,
            None => {
                // Final fallback to primary_acc if it wasn't already tried in active_pool
                if !tried_probe_ids.contains(&primary_acc.id) {
                    let tok = self
                        .get_start_page_token(primary_acc, drive_id, is_team_drive)
                        .await?;
                    (tok, primary_acc.clone())
                } else {
                    return Err(last_probe_err.unwrap_or_else(|| {
                        anyhow!("号池内暂无可用账号获取 startPageToken，请检查账号授权状态")
                    }));
                }
            }
        };

        // Probe oldest & newest modifiedTime using the verified healthy carrier account
        let min_ts = self
            .probe_drive_modified_time(&probe_acc, drive_id, is_team_drive, true)
            .await
            .ok()
            .flatten();
        let max_ts = self
            .probe_drive_modified_time(&probe_acc, drive_id, is_team_drive, false)
            .await
            .ok()
            .flatten();

        let (Some(lo), Some(hi)) = (min_ts, max_ts) else {
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(
                    &probe_acc,
                    drive_id,
                    is_team_drive,
                    ctrl_ref,
                    |p, n| on_progress(p, n, 1, false),
                )
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        };

        let init_shard_count = if plan.calibrate {
            (effective_initial * 3).clamp(6, 64)
        } else {
            (effective_initial * 2).clamp(2, 512)
        };
        let shards = Self::build_time_shards(lo, hi, init_shard_count);
        if shards.len() <= 1 {
            let ctrl_ref = control.as_deref();
            let res = self
                .pull_full_drive_tree_controlled(
                    &probe_acc,
                    drive_id,
                    is_team_drive,
                    ctrl_ref,
                    |p, n| on_progress(p, n, 1, false),
                )
                .await?;
            return Ok(res.map(|(tok, nodes)| PooledPullResult {
                start_token: tok,
                nodes,
                used_workers: 1,
                calibrated_workers: if plan.calibrate { Some(1) } else { None },
                calibration_finalized: true,
            }));
        }

        // Load newest shards first so workers hit dense recent regions immediately and
        // can work-steal/bisect while sparse older shards finish in parallel.
        let queue = Arc::new(Mutex::new(VecDeque::from(
            shards.into_iter().rev().collect::<Vec<_>>(),
        )));
        let active_workers = Arc::new(AtomicUsize::new(0));
        let target_workers = Arc::new(AtomicUsize::new(effective_initial));
        let calibrating_flag = Arc::new(std::sync::atomic::AtomicBool::new(plan.calibrate));
        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let notify = Arc::new(tokio::sync::Notify::new());
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let collected = Arc::new(Mutex::new(HashMap::<String, CloudNode>::new()));
        let pages_counter = Arc::new(AtomicUsize::new(0));
        let nodes_counter = Arc::new(AtomicUsize::new(0));
        let rate_limit_counter = Arc::new(AtomicUsize::new(0));
        let progress_cb: Arc<dyn Fn(usize, usize, usize, bool) + Send + Sync> = Arc::new(on_progress);
        let log_cb: Arc<dyn Fn(String) + Send + Sync> = Arc::new(on_calibration_log);
        let pool_accounts_arc = Arc::new(active_pool);
        let first_err: Arc<Mutex<Option<anyhow::Error>>> = Arc::new(Mutex::new(None));
        let cancelled_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let handles: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));

        let spawn_worker = {
            let hub = self.clone();
            let q = queue.clone();
            let active_w = active_workers.clone();
            let target_w = target_workers.clone();
            let cal_f = calibrating_flag.clone();
            let done_f = done_flag.clone();
            let nfy = notify.clone();
            let dnfy = done_notify.clone();
            let coll = collected.clone();
            let pc = pages_counter.clone();
            let nc = nodes_counter.clone();
            let rlc = rate_limit_counter.clone();
            let cb = progress_cb.clone();
            let accts = pool_accounts_arc.clone();
            let ctrl = control.clone();
            let err_slot = first_err.clone();
            let canc = cancelled_flag.clone();
            let pkey = pool_key.to_string();
            let did = drive_id.to_string();
            let handles_ref = handles.clone();

            Arc::new(move |worker_idx: usize| {
                let hub = hub.clone();
                let q = q.clone();
                let active_w = active_w.clone();
                let target_w = target_w.clone();
                let cal_f = cal_f.clone();
                let done_f = done_f.clone();
                let nfy = nfy.clone();
                let dnfy = dnfy.clone();
                let coll = coll.clone();
                let pc = pc.clone();
                let nc = nc.clone();
                let rlc = rlc.clone();
                let cb = cb.clone();
                let accts = accts.clone();
                let ctrl = ctrl.clone();
                let err_slot = err_slot.clone();
                let canc = canc.clone();
                let pkey = pkey.clone();
                let did = did.clone();

                let jh = tokio::spawn(async move {
                    let split_ctx = ShardSplitCtx {
                        queue: q.clone(),
                        active_workers: active_w.clone(),
                        target_workers: target_w.clone(),
                        lo_hint: lo,
                    };
                    let shard_progress = {
                        let cb_i = cb.clone();
                        let tw_i = target_w.clone();
                        let cf_i = cal_f.clone();
                        move |p: usize, n: usize| {
                            cb_i(p, n, tw_i.load(Ordering::Relaxed), cf_i.load(Ordering::Relaxed));
                        }
                    };

                    loop {
                        let shard = loop {
                            if done_f.load(Ordering::SeqCst)
                                || canc.load(Ordering::Relaxed)
                                || err_slot.lock().is_some()
                            {
                                return;
                            }
                            // Graceful scale-down: workers above target_workers exit cleanly between shards
                            if worker_idx >= target_w.load(Ordering::SeqCst) {
                                return;
                            }
                            if let Some(ref c) = ctrl {
                                if c.wait_if_paused_or_cancelled().await {
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                            }
                            let popped = {
                                let mut ql = q.lock();
                                if let Some(s) = ql.pop_front() {
                                    active_w.fetch_add(1, Ordering::SeqCst);
                                    Some(s)
                                } else {
                                    None
                                }
                            };
                            if let Some(s) = popped {
                                break s;
                            }
                            if active_w.load(Ordering::SeqCst) == 0 {
                                done_f.store(true, Ordering::SeqCst);
                                nfy.notify_waiters();
                                dnfy.notify_waiters();
                                return;
                            }
                            let _ = tokio::time::timeout(Duration::from_millis(200), nfy.notified())
                                .await;
                        };

                        let _worker_guard = ActiveWorkerGuard(active_w.clone(), nfy.clone());

                        let mut tried = HashSet::new();
                        let max_try = accts.len().clamp(1, 5);
                        let mut shard_ok = false;
                        let mut last_e = anyhow!("号池内无可用账号");

                        for _ in 0..max_try {
                            if let Some(ref c) = ctrl {
                                if c.wait_if_paused_or_cancelled().await {
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                            }
                            if done_f.load(Ordering::SeqCst)
                                || canc.load(Ordering::Relaxed)
                                || err_slot.lock().is_some()
                            {
                                return;
                            }
                            let Some(acc) = hub.select_from_pool(
                                &pkey,
                                strategy,
                                &accts,
                                &did,
                                &tried,
                                false,
                            ) else {
                                break;
                            };
                            tried.insert(acc.id.clone());
                            let call_guard = hub.begin_account_call(&acc.id);
                            match hub
                                .pull_single_time_shard(
                                    &acc,
                                    &did,
                                    is_team_drive,
                                    &shard,
                                    ctrl.as_deref(),
                                    Some(done_f.as_ref()),
                                    Some(dnfy.as_ref()),
                                    &pc,
                                    &nc,
                                    Some(&split_ctx),
                                    &shard_progress,
                                )
                                .await
                            {
                                Ok(ShardPullOutcome::Completed(batch, split_subs)) => {
                                    call_guard.mark_success();
                                    {
                                        let mut map = coll.lock();
                                        for n in batch {
                                            map.insert(n.id.clone(), n);
                                        }
                                    }
                                    if let Some(subs) = split_subs {
                                        {
                                            let mut ql = q.lock();
                                            for sub in subs {
                                                ql.push_back(sub);
                                            }
                                        }
                                        nfy.notify_waiters();
                                    }
                                    shard_ok = true;
                                    break;
                                }
                                Ok(ShardPullOutcome::Cancelled) => {
                                    call_guard.mark_success();
                                    canc.store(true, Ordering::Relaxed);
                                    done_f.store(true, Ordering::SeqCst);
                                    nfy.notify_waiters();
                                    dnfy.notify_waiters();
                                    return;
                                }
                                Ok(ShardPullOutcome::PeerAborted) => {
                                    drop(call_guard);
                                    return;
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    let kind = GoogleDriveHub::classify_error(&msg);
                                    if kind == PoolErrorKind::RateLimited {
                                        rlc.fetch_add(1, Ordering::Relaxed);
                                    }
                                    call_guard.mark_error();
                                    hub.record_pool_error(
                                        &acc.id,
                                        &did,
                                        kind,
                                        cooldown_base_secs,
                                        &msg,
                                    );
                                    last_e = e;
                                    if kind == PoolErrorKind::Fatal {
                                        break;
                                    }
                                }
                            }
                        }

                        if !shard_ok {
                            let mut slot = err_slot.lock();
                            if slot.is_none() {
                                *slot = Some(last_e);
                            }
                            done_f.store(true, Ordering::SeqCst);
                            nfy.notify_waiters();
                            dnfy.notify_waiters();
                            break;
                        }
                    }
                });
                handles_ref.lock().push(jh);
            })
        };

        let pull_started = Instant::now();
        for idx in 0..effective_initial {
            spawn_worker(idx);
        }

        // Optional live ramp-up calibration supervisor (runs every 4s when plan.calibrate == true)
        let calibrator_state = Arc::new(Mutex::new(RampUpCalibrator::new_with_start(
            effective_initial,
            stream_cap,
        )));
        let supervisor_handle = if plan.calibrate && stream_cap > effective_initial {
            let cal_arc = calibrator_state.clone();
            let done_f = done_flag.clone();
            let dnfy = done_notify.clone();
            let nfy = notify.clone();
            let target_w = target_workers.clone();
            let cal_f = calibrating_flag.clone();
            let nc = nodes_counter.clone();
            let pc = pages_counter.clone();
            let rlc = rate_limit_counter.clone();
            let spawn_fn = spawn_worker.clone();
            let log_fn = log_cb.clone();
            let ctrl = control.clone();
            let mut spawned_max = effective_initial;

            Some(tokio::spawn(async move {
                let mut prev_nodes = nc.load(Ordering::Relaxed);
                let mut prev_pages = pc.load(Ordering::Relaxed);
                let mut prev_rl = rlc.load(Ordering::Relaxed);
                let mut last_tick = Instant::now();

                loop {
                    if done_f.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = tokio::time::timeout(Duration::from_secs(4), dnfy.notified()).await;
                    if done_f.load(Ordering::SeqCst) {
                        break;
                    }
                    // Skip sampling window if user paused the job
                    if ctrl.as_deref().map(|c| c.is_paused()).unwrap_or(false) {
                        last_tick = Instant::now();
                        prev_nodes = nc.load(Ordering::Relaxed);
                        prev_pages = pc.load(Ordering::Relaxed);
                        prev_rl = rlc.load(Ordering::Relaxed);
                        continue;
                    }

                    let elapsed = last_tick.elapsed().as_secs_f64();
                    last_tick = Instant::now();
                    let cur_nodes = nc.load(Ordering::Relaxed);
                    let cur_pages = pc.load(Ordering::Relaxed);
                    let cur_rl = rlc.load(Ordering::Relaxed);
                    let d_nodes = cur_nodes.saturating_sub(prev_nodes);
                    let d_pages = cur_pages.saturating_sub(prev_pages);
                    let d_rl = cur_rl.saturating_sub(prev_rl);
                    prev_nodes = cur_nodes;
                    prev_pages = cur_pages;
                    prev_rl = cur_rl;

                    // Ignore empty warm-up window if zero pages completed yet
                    if d_pages == 0 && d_rl == 0 {
                        continue;
                    }

                    let (decision, prev_w_log, window_nps) = {
                        let mut cal = cal_arc.lock();
                        let cur_w = cal.current_workers;
                        let nps = d_nodes as f64 / elapsed.max(0.1);
                        let dec = cal.evaluate_window(d_nodes, d_pages, elapsed, d_rl);
                        (dec, cur_w, nps)
                    };

                    match decision {
                        RampDecision::ScaleUp(new_w) => {
                            target_w.store(new_w, Ordering::SeqCst);
                            for idx in spawned_max..new_w {
                                if done_f.load(Ordering::SeqCst) {
                                    break;
                                }
                                spawn_fn(idx);
                            }
                            if new_w > spawned_max {
                                spawned_max = new_w;
                            }
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] {} 流窗口吞吐 {:.0} 节点/s → 实时扩容至 {} 流",
                                prev_w_log, window_nps, new_w
                            ));
                        }
                        RampDecision::BackoffAndLock(locked_w) => {
                            target_w.store(locked_w, Ordering::SeqCst);
                            cal_f.store(false, Ordering::SeqCst);
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] {} 流触发限流，已回退并锁定最优流数：{} 流",
                                prev_w_log, locked_w
                            ));
                            break;
                        }
                        RampDecision::PlateauLock(locked_w) => {
                            target_w.store(locked_w, Ordering::SeqCst);
                            cal_f.store(false, Ordering::SeqCst);
                            nfy.notify_waiters();
                            log_fn(format!(
                                "[探顶校对] 吞吐已达平台甜点（本窗口 {:.0} 节点/s），锁定最优流数：{} 流",
                                window_nps, locked_w
                            ));
                            break;
                        }
                        RampDecision::KeepMeasuring => {}
                    }
                }
            }))
        } else {
            None
        };

        // Drain all worker handles (loop in case supervisor spawned more while earlier ones finished)
        loop {
            let batch: Vec<tokio::task::JoinHandle<()>> = {
                let mut h = handles.lock();
                h.drain(..).collect()
            };
            if batch.is_empty() {
                if done_flag.load(Ordering::SeqCst)
                    || cancelled_flag.load(Ordering::Relaxed)
                    || first_err.lock().is_some()
                {
                    break;
                }
                let _ = tokio::time::timeout(Duration::from_millis(100), done_notify.notified()).await;
                let still_empty = handles.lock().is_empty();
                if still_empty && active_workers.load(Ordering::SeqCst) == 0 && queue.lock().is_empty() {
                    done_flag.store(true, Ordering::SeqCst);
                    done_notify.notify_waiters();
                    break;
                }
                continue;
            }
            for jh in batch {
                let _ = jh.await;
            }
            if active_workers.load(Ordering::SeqCst) == 0 && queue.lock().is_empty() {
                done_flag.store(true, Ordering::SeqCst);
                done_notify.notify_waiters();
                break;
            }
        }

        if let Some(sup) = supervisor_handle {
            done_flag.store(true, Ordering::SeqCst);
            done_notify.notify_waiters();
            let _ = sup.await;
        }
        // Await any straggler worker handle spawned right before done_flag
        let leftovers: Vec<_> = handles.lock().drain(..).collect();
        for jh in leftovers {
            let _ = jh.await;
        }

        if cancelled_flag.load(Ordering::Relaxed)
            || control.as_deref().map(|c| c.is_cancelled()).unwrap_or(false)
        {
            return Ok(None);
        }
        if let Some(err) = first_err.lock().take() {
            return Err(err);
        }

        let map = Arc::try_unwrap(collected)
            .map(|m| m.into_inner())
            .unwrap_or_else(|arc| arc.lock().clone());
        let nodes: Vec<CloudNode> = map.into_values().collect();
        let pull_elapsed = pull_started.elapsed().as_secs_f64();
        let (final_calibrated, calibration_finalized) = if plan.calibrate {
            let (w, fin) = calibrator_state
                .lock()
                .finalize_calibration(nodes.len(), pull_elapsed);
            (Some(w), fin)
        } else {
            (None, true)
        };
        let used_workers = final_calibrated.unwrap_or_else(|| target_workers.load(Ordering::Relaxed));
        Ok(Some(PooledPullResult {
            start_token,
            nodes,
            used_workers,
            calibrated_workers: final_calibrated,
            calibration_finalized,
        }))
    }
}
