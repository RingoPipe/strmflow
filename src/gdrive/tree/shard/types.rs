use crate::gdrive::RequestAbortCtx;
use crate::models::CloudNode;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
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
    pub(in crate::gdrive::tree) queue: Arc<Mutex<VecDeque<TimeShard>>>,
    pub(in crate::gdrive::tree) active_workers: Arc<AtomicUsize>,
    pub(in crate::gdrive::tree) target_workers: Arc<AtomicUsize>,
    pub(in crate::gdrive::tree) lo_hint: i64,
}

pub(in crate::gdrive) struct ShardExecCtx<'a> {
    pub(in crate::gdrive) abort_ctx: RequestAbortCtx<'a>,
    pub(in crate::gdrive) pages_counter: &'a AtomicUsize,
    pub(in crate::gdrive) nodes_counter: &'a AtomicUsize,
    pub(in crate::gdrive) split_ctx: Option<&'a ShardSplitCtx>,
    pub(in crate::gdrive) on_progress: &'a (dyn Fn(usize, usize) + Send + Sync),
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
