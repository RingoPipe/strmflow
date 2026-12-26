use super::types::{ShardSplitCtx, TimeShard};
use std::sync::atomic::Ordering;

pub fn build_time_shards(min_ts: i64, max_ts: i64, shard_count: usize) -> Vec<TimeShard> {
    let k = shard_count.clamp(1, 512);
    if k <= 1 || max_ts <= min_ts.saturating_add(60) {
        return vec![TimeShard::new(None, None, 0)];
    }
    let span = i128::from(max_ts) - i128::from(min_ts);
    let mut boundaries: Vec<i64> = Vec::new();
    for i in 1..k {
        let t = (i128::from(min_ts) + (span * i128::from(i as u64)) / i128::from(k as u64)) as i64;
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
    let span = i128::from(ceil_ts) - i128::from(floor_ts);
    let mut boundaries: Vec<i64> = Vec::new();
    for i in 1..k {
        let t =
            (i128::from(floor_ts) + (span * i128::from(i as u64)) / i128::from(k as u64)) as i64;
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

pub(super) fn try_split_active_shard(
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
        return split_time_shard_remaining(shard, ctx.lo_hint, cursor_ts, pieces);
    }
    None
}
