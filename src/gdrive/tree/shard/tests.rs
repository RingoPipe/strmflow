use super::partition::try_split_active_shard;
use super::query::{build_shard_page_query, build_shard_query_expr, collect_shard_page_nodes};
use super::types::{ShardSplitCtx, TimeShard};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

#[test]
fn build_shard_query_expr_handles_open_and_bounded_shards() {
    let open = TimeShard::new(None, None, 0);
    assert_eq!(build_shard_query_expr(&open), "trashed = false");

    let bounded = TimeShard::new(Some(1_700_000_000), Some(1_700_100_000), 1);
    let expr = build_shard_query_expr(&bounded);
    assert!(expr.starts_with("trashed = false"));
    assert!(expr.contains("modifiedTime >= '2023-11-14T22:13:20Z'"));
    assert!(expr.contains("modifiedTime < '2023-11-16T02:00:00Z'"));
}

#[test]
fn build_shard_page_query_sets_corpora_order_and_page_token() {
    let team_q = build_shard_page_query("trashed = false", "drv_team", true, true, "tok_2");
    assert!(team_q.contains(&("orderBy", "modifiedTime desc".to_string())));
    assert!(team_q.contains(&("corpora", "drive".to_string())));
    assert!(team_q.contains(&("driveId", "drv_team".to_string())));
    assert!(team_q.contains(&("pageToken", "tok_2".to_string())));

    let user_q = build_shard_page_query("trashed = false", "root", true, false, "");
    assert!(!user_q.iter().any(|(k, _)| *k == "orderBy"));
    assert!(user_q.contains(&("corpora", "user".to_string())));
    assert!(!user_q.iter().any(|(k, _)| *k == "driveId"));
    assert!(!user_q.iter().any(|(k, _)| *k == "pageToken"));
}

#[test]
fn collect_shard_page_nodes_tracks_monotonicity_and_min_seen_ts() {
    let payload = json!({
        "files": [
            { "id": "f1", "name": "a.mkv", "mimeType": "video/x-matroska", "modifiedTime": "2024-01-10T00:00:10Z" },
            { "id": "f2", "name": "b.mkv", "mimeType": "video/x-matroska", "modifiedTime": "2024-01-10T00:00:05Z" },
            { "id": "f3", "name": "c.mkv", "mimeType": "video/x-matroska", "modifiedTime": "2024-01-10T00:00:20Z" }
        ]
    });

    let mut out = Vec::new();
    let mut is_monotonic_desc = true;
    let mut prev_mtime = None;
    let mut min_seen_ts = None;

    let added = collect_shard_page_nodes(
        &payload,
        "drv1",
        &mut out,
        &mut is_monotonic_desc,
        &mut prev_mtime,
        &mut min_seen_ts,
    );

    assert_eq!(added, 3);
    assert_eq!(out.len(), 3);
    assert!(!is_monotonic_desc);
    assert_eq!(min_seen_ts, Some(1_704_844_805));
    assert_eq!(prev_mtime, Some(1_704_844_820));
}

#[test]
fn try_split_active_shard_only_splits_when_workers_are_idle_and_queue_empty() {
    let shard = TimeShard::new(Some(1_700_000_000), Some(1_700_400_000), 0);
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    let ctx = ShardSplitCtx {
        queue: Arc::clone(&queue),
        active_workers: Arc::new(AtomicUsize::new(2)),
        target_workers: Arc::new(AtomicUsize::new(4)),
        lo_hint: 1_699_000_000,
    };

    let split = try_split_active_shard(&shard, Some(&ctx), Some(1_700_300_000));
    assert_eq!(split.as_ref().map(Vec::len), Some(3));

    queue.lock().push_back(TimeShard::new(None, None, 0));
    assert!(try_split_active_shard(&shard, Some(&ctx), Some(1_700_300_000)).is_none());

    queue.lock().clear();
    ctx.active_workers
        .store(4, std::sync::atomic::Ordering::SeqCst);
    assert!(try_split_active_shard(&shard, Some(&ctx), Some(1_700_300_000)).is_none());
}
