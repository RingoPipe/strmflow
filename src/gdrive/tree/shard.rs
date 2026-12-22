use super::super::{AbortReason, ControlledJsonOutcome, GoogleDriveHub, RequestAbortCtx};
use crate::models::{CloudNode, GoogleAccount};
use anyhow::Result;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

pub(in crate::gdrive) enum ShardPullOutcome {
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
    pub retry_count: u8,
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
            retry_count: 0,
        }
    }
}

pub(in crate::gdrive) struct ShardSplitCtx {
    pub(super) queue: Arc<Mutex<VecDeque<TimeShard>>>,
    pub(super) active_workers: Arc<AtomicUsize>,
    pub(super) target_workers: Arc<AtomicUsize>,
    pub(super) lo_hint: i64,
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

impl GoogleDriveHub {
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
        sub_shards.push(TimeShard::new(
            shard.start_ts,
            Some(boundaries[0]),
            next_depth,
        ));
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

    pub(super) async fn probe_drive_modified_time(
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
        let files_url = self.drive_v3_url("/files");
        let val = self.get_json_with_retry(acc, &files_url, &q).await?;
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
    pub(in crate::gdrive) async fn pull_single_time_shard(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::job_control::JobControl>,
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

    fn build_shard_query_expr(shard: &TimeShard) -> String {
        let mut q_expr = "trashed = false".to_string();
        if let Some(ref s) = shard.start_iso {
            q_expr.push_str(&format!(" and modifiedTime >= '{}'", s));
        }
        if let Some(ref e) = shard.end_iso {
            q_expr.push_str(&format!(" and modifiedTime < '{}'", e));
        }
        q_expr
    }

    fn build_shard_page_query(
        q_expr: &str,
        drive_id: &str,
        is_team_drive: bool,
        use_order_by_desc: bool,
        page_token: &str,
    ) -> Vec<(&'static str, String)> {
        let mut q = vec![
            ("pageSize", "1000".to_string()),
            ("q", q_expr.to_string()),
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
            q.push(("pageToken", page_token.to_string()));
        }
        q
    }

    fn collect_shard_page_nodes(
        val: &serde_json::Value,
        drive_id: &str,
        out: &mut Vec<CloudNode>,
        is_monotonic_desc: &mut bool,
        prev_mtime: &mut Option<i64>,
        min_seen_ts: &mut Option<i64>,
    ) -> usize {
        let mut added = 0usize;
        if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
            for f in files {
                if let Some(node) = Self::parse_file_json(f, drive_id) {
                    if node.modified_time > 0 {
                        if let Some(prev) = *prev_mtime {
                            if node.modified_time > prev + 1 {
                                *is_monotonic_desc = false;
                            }
                        }
                        *prev_mtime = Some(node.modified_time);
                        *min_seen_ts = Some(
                            min_seen_ts.map_or(node.modified_time, |m| m.min(node.modified_time)),
                        );
                    }
                    out.push(node);
                    added += 1;
                }
            }
        }
        added
    }

    fn try_split_active_shard(
        shard: &TimeShard,
        split_ctx: Option<&ShardSplitCtx>,
        min_seen_ts: Option<i64>,
    ) -> Option<Vec<TimeShard>> {
        let (ctx, cursor_ts) = (split_ctx?, min_seen_ts?);
        let target = ctx.target_workers.load(Ordering::SeqCst);
        let active = ctx.active_workers.load(Ordering::SeqCst);
        if active < target && ctx.queue.lock().is_empty() {
            let idle = target.saturating_sub(active);
            let pieces = (idle + 1).clamp(2, 8);
            return Self::split_time_shard_remaining(shard, ctx.lo_hint, cursor_ts, pieces);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    async fn pull_single_time_shard_pass(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        control: Option<&crate::job_control::JobControl>,
        done_flag: Option<&AtomicBool>,
        done_notify: Option<&tokio::sync::Notify>,
        pages_counter: &AtomicUsize,
        nodes_counter: &AtomicUsize,
        split_ctx: Option<&ShardSplitCtx>,
        use_order_by_desc: bool,
        on_progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<ShardPullOutcome> {
        let q_expr = Self::build_shard_query_expr(shard);
        let (mut out, mut page_token, mut pages_in_shard) = (Vec::new(), String::new(), 0usize);
        let (mut is_monotonic_desc, mut prev_mtime, mut min_seen_ts) =
            (use_order_by_desc, None, None);

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(ShardPullOutcome::Cancelled);
                }
            }
            if done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
                return Ok(ShardPullOutcome::PeerAborted);
            }
            let q = Self::build_shard_page_query(
                &q_expr,
                drive_id,
                is_team_drive,
                use_order_by_desc,
                &page_token,
            );
            let abort_ctx = RequestAbortCtx::new(control, done_flag, done_notify);
            let files_url = self.drive_v3_url("/files");
            let val = match self
                .get_json_with_retry_controlled(acc, &files_url, &q, Some(abort_ctx))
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
            let added = Self::collect_shard_page_nodes(
                &val,
                drive_id,
                &mut out,
                &mut is_monotonic_desc,
                &mut prev_mtime,
                &mut min_seen_ts,
            );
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
                if let Some(sub_shards) =
                    Self::try_split_active_shard(shard, split_ctx, min_seen_ts)
                {
                    return Ok(ShardPullOutcome::Completed(out, Some(sub_shards)));
                }
            }
            match self.sleep_list_delay(Some(abort_ctx)).await {
                Some(AbortReason::UserCancelled) => return Ok(ShardPullOutcome::Cancelled),
                Some(AbortReason::PeerAborted) => return Ok(ShardPullOutcome::PeerAborted),
                None => {}
            }
        }
        Ok(ShardPullOutcome::Completed(out, None))
    }
}
