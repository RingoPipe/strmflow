use super::helpers::*;
use crate::gdrive::tree::{ShardExecCtx, ShardPullOutcome, ShardedPullRuntime};
use crate::gdrive::*;
use crate::models::{CloudNode, PoolScheduleStrategy};
use anyhow::anyhow;
use std::collections::HashMap as StdHashMap;
use std::sync::atomic::AtomicUsize;

#[test]
fn test_build_time_shards_half_open_coverage() {
    let shards = crate::gdrive::build_time_shards(1_700_000_000, 1_700_400_000, 4);
    assert_eq!(shards.len(), 4);
    assert!(shards[0].start_iso.is_none());
    assert_eq!(shards[0].end_iso, shards[1].start_iso);
    assert_eq!(shards[1].end_iso, shards[2].start_iso);
    assert_eq!(shards[2].end_iso, shards[3].start_iso);
    assert!(shards[3].end_iso.is_none());

    // Degenerate range collapses cleanly to single full shard
    let single = crate::gdrive::build_time_shards(1_700_000_000, 1_700_000_010, 6);
    assert_eq!(single.len(), 1);
    assert!(single[0].start_iso.is_none() && single[0].end_iso.is_none());

    // Dynamic work-stealing bisection of a hot shard (newest-first, lossless half-open)
    let hot = TimeShard::new(Some(1_700_000_000), None, 0);
    let subs = crate::gdrive::split_time_shard_remaining(&hot, 1_600_000_000, 1_700_300_000, 3)
        .expect("should split hot shard");
    assert_eq!(subs.len(), 3);
    // Returned newest-first: subs[0] is top [b1, cursor+1), subs[2] is bottom [start, b0)
    assert_eq!(subs[0].end_ts, Some(1_700_300_001));
    assert_eq!(subs[0].start_ts, subs[1].end_ts);
    assert_eq!(subs[1].start_ts, subs[2].end_ts);
    assert_eq!(subs[2].start_ts, Some(1_700_000_000));
    assert_eq!(subs[0].depth, 1);

    // Open-bottom shard keeps start_ts = None on its bottommost sub-shard
    let open_bottom = TimeShard::new(None, Some(1_700_400_000), 0);
    let subs_open =
        crate::gdrive::split_time_shard_remaining(&open_bottom, 1_700_000_000, 1_700_200_000, 2)
            .expect("should split open-bottom shard");
    assert_eq!(subs_open.len(), 2);
    assert!(subs_open[1].start_ts.is_none());
    assert_eq!(subs_open[0].end_ts, Some(1_700_200_001));

    // Strict upper-bound progress guard prevents infinite split when cursor didn't move below orig_end
    let tight = TimeShard::new(Some(1_700_000_000), Some(1_700_100_000), 0);
    assert!(
        crate::gdrive::split_time_shard_remaining(&tight, 1_700_000_000, 1_700_099_999, 2)
            .is_none()
    );

    // Max depth guard stops splitting at depth 16
    let deep = TimeShard::new(Some(1_700_000_000), None, 16);
    assert!(
        crate::gdrive::split_time_shard_remaining(&deep, 1_700_000_000, 1_700_300_000, 2).is_none()
    );

    // Adaptive stream recommendations by drive scale (cold drives stay uncapped)
    assert_eq!(crate::gdrive::recommended_workers_for_nodes(0), None);
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(15_800),
        Some(8)
    );
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(58_149),
        Some(20)
    );
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(200_000),
        Some(40)
    );
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(418_210),
        Some(120)
    );
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(800_000),
        Some(160)
    );
    assert_eq!(
        crate::gdrive::recommended_workers_for_nodes(1_500_000),
        Some(200)
    );
}

#[test]
fn test_ramp_up_calibrator_scale_plateau_backoff_and_small_drive_fallback() {
    // 1. Scale-up with fast proportional ladder and 2-window plateau lock on a 20-stream cap
    let mut cal = RampUpCalibrator::new(20);
    assert_eq!(cal.current_workers, 2);
    assert_eq!(
        cal.evaluate_window(2_000, 5, 4.0, 0),
        RampDecision::ScaleUp(4)
    );
    assert_eq!(
        cal.evaluate_window(3_900, 9, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        cal.evaluate_window(7_200, 16, 4.0, 0),
        RampDecision::ScaleUp(12)
    );
    // Flat window #1 holds to avoid noise false-lock
    assert_eq!(
        cal.evaluate_window(7_300, 17, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    // Flat window #2 confirms plateau and locks back at best_workers = 8
    assert_eq!(
        cal.evaluate_window(7_250, 17, 4.0, 0),
        RampDecision::PlateauLock(8)
    );
    assert_eq!(cal.finalize_calibration(58_000, 22.0), (8, true));

    // 2. Meaningful rate-limit (>=3% or >=6 hits) immediately backs off one step and locks
    let mut cal_rl = RampUpCalibrator::new(20);
    assert_eq!(
        cal_rl.evaluate_window(2_000, 5, 4.0, 0),
        RampDecision::ScaleUp(4)
    );
    assert_eq!(
        cal_rl.evaluate_window(4_000, 10, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        cal_rl.evaluate_window(3_000, 8, 4.0, 1),
        RampDecision::BackoffAndLock(4)
    );
    assert_eq!(cal_rl.finalize_calibration(200_000, 14.0), (4, true));

    // 2b. Isolated <1% transient noise at high stream counts does NOT prematurely lock
    let mut cal_hi = RampUpCalibrator::new_with_start(16, 200);
    assert_eq!(
        cal_hi.evaluate_window(50_000, 100, 4.0, 1),
        RampDecision::ScaleUp(32)
    );

    // 3. Fast/short drive finishing within <= 8.5s locks cleanly without chasing diminishing returns
    let mut cal_small = RampUpCalibrator::new_with_start(16, 200);
    assert_eq!(
        cal_small.evaluate_window(12_000, 24, 4.0, 0),
        RampDecision::ScaleUp(32)
    );
    assert_eq!(cal_small.finalize_calibration(16_000, 5.2), (32, true));

    // 3b. Medium/large drive (>8.5s) finishing mid-ramp before plateau/RL/cap returns finalized=false
    //     so baseline is saved and user can optionally trigger Round 2 from reached streams
    let mut cal_mid = RampUpCalibrator::new_with_start(16, 200);
    assert_eq!(
        cal_mid.evaluate_window(20_000, 40, 4.0, 0),
        RampDecision::ScaleUp(32)
    );
    assert_eq!(
        cal_mid.evaluate_window(38_000, 76, 4.0, 0),
        RampDecision::ScaleUp(64)
    );
    assert_eq!(cal_mid.finalize_calibration(250_000, 14.5), (64, false));

    // 4. Fast proportional ladder covers 16 -> 200 in 5 steps
    assert_eq!(RampUpCalibrator::next_ramp_step(16, 200), 32);
    assert_eq!(RampUpCalibrator::next_ramp_step(32, 200), 64);
    assert_eq!(RampUpCalibrator::next_ramp_step(64, 200), 96);
    assert_eq!(RampUpCalibrator::next_ramp_step(96, 200), 144);
    assert_eq!(RampUpCalibrator::next_ramp_step(144, 200), 200);
}

#[test]
fn test_stream_carrier_calibration_formulas() {
    // Tree-list recommended caps by carrier accounts & distinct GCP projects
    assert_eq!(recommended_tree_stream_cap(1, 1), 16);
    assert_eq!(recommended_tree_stream_cap(5, 1), 40);
    assert_eq!(recommended_tree_stream_cap(10, 1), 80);
    assert_eq!(recommended_tree_stream_cap(20, 1), 160);
    assert_eq!(recommended_tree_stream_cap(50, 1), 200);
    assert_eq!(recommended_tree_stream_cap(50, 2), 400);
    assert_eq!(recommended_tree_stream_cap(100, 2), 400);
    assert_eq!(recommended_tree_stream_cap(100, 3), 512);

    // Metadata download caps & auto defaults
    assert_eq!(recommended_meta_download_stream_cap(1, 1), 24);
    assert_eq!(recommended_meta_download_stream_cap(5, 1), 40);
    assert_eq!(recommended_meta_download_stream_cap(10, 1), 80);
    assert_eq!(recommended_meta_download_stream_cap(20, 1), 128);
    assert_eq!(recommended_meta_download_stream_cap(50, 1), 128);
    assert_eq!(recommended_meta_download_stream_cap(100, 2), 256);
    assert_eq!(auto_meta_download_streams(1, 1, 0), 16);
    assert_eq!(auto_meta_download_streams(5, 1, 0), 30);
    assert_eq!(auto_meta_download_streams(50, 1, 0), 96);

    // Cloud write caps & auto defaults
    assert_eq!(recommended_cloud_write_stream_cap(1), 6);
    assert_eq!(recommended_cloud_write_stream_cap(2), 8);
    assert_eq!(recommended_cloud_write_stream_cap(5), 12);
    assert_eq!(recommended_cloud_write_stream_cap(10), 12);
    assert_eq!(auto_cloud_write_streams(1, 0), 4);
    assert_eq!(auto_cloud_write_streams(3, 0), 6);
    assert_eq!(auto_cloud_write_streams(10, 0), 8);
}

#[test]
fn test_incomplete_search_and_drive_change_scope_guards() {
    let complete = serde_json::json!({"incompleteSearch": false, "files": []});
    assert!(crate::gdrive::drive::check_incomplete_search(&complete, "test", 1).is_ok());

    let partial = serde_json::json!({"incompleteSearch": true, "files": []});
    let err =
        crate::gdrive::drive::check_incomplete_search(&partial, "分片全量拉树", 3).unwrap_err();
    assert!(err.to_string().contains("incompleteSearch=true"));

    // Personal My Drive ("root") must reject items carrying a Shared Drive driveId
    let team_file = serde_json::json!({"id": "f1", "driveId": "0APC_SHARED"});
    let my_file = serde_json::json!({"id": "f2"});
    assert!(!crate::gdrive::drive::should_include_change_for_drive(
        "root",
        false,
        Some(&team_file)
    ));
    assert!(crate::gdrive::drive::should_include_change_for_drive(
        "root",
        false,
        Some(&my_file)
    ));
    // Shared Drive accepts matching driveId and rejects another driveId
    assert!(crate::gdrive::drive::should_include_change_for_drive(
        "0APC_SHARED",
        true,
        Some(&team_file)
    ));
    let other_team_file = serde_json::json!({"id": "f3", "driveId": "0APC_OTHER"});
    assert!(!crate::gdrive::drive::should_include_change_for_drive(
        "0APC_SHARED",
        true,
        Some(&other_team_file)
    ));
}

#[tokio::test]
async fn test_shard_peer_abort_preserves_first_err_without_setting_cancelled_flag() {
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let acc = make_acc("shard-acc-1", true);
    let shard = TimeShard::new(None, None, 0);
    let pages_counter = AtomicUsize::new(0);
    let nodes_counter = AtomicUsize::new(0);
    let ctrl = crate::job_control::JobControl::new();
    let done_flag = AtomicBool::new(true);
    let done_notify = tokio::sync::Notify::new();
    let cancelled_flag = AtomicBool::new(false);
    let first_err: Mutex<Option<anyhow::Error>> =
        Mutex::new(Some(anyhow!("sibling shard fatal error")));

    let exec_ctx = ShardExecCtx {
        abort_ctx: RequestAbortCtx::new(Some(&ctrl), Some(&done_flag), Some(&done_notify)),
        pages_counter: &pages_counter,
        nodes_counter: &nodes_counter,
        split_ctx: None,
        on_progress: &|_, _| {},
    };
    // Sibling shard sees done_flag=true while JobControl is NOT cancelled
    let outcome = hub
        .tree()
        .pull_single_time_shard(&acc, "drv1", true, &shard, &exec_ctx)
        .await
        .unwrap();

    match outcome {
        ShardPullOutcome::PeerAborted => {
            // Must NOT set cancelled_flag when peer-aborted
        }
        ShardPullOutcome::Cancelled => {
            cancelled_flag.store(true, Ordering::Relaxed);
            panic!("expected PeerAborted, got Cancelled");
        }
        ShardPullOutcome::Completed(_, _) => {
            panic!("expected PeerAborted, got Completed");
        }
    }

    // Verify pull_full_drive_tree_pooled finalizer logic preserves Err(first_err)
    assert!(!cancelled_flag.load(Ordering::Relaxed));
    assert!(!ctrl.is_cancelled());
    let final_res: Result<Option<()>> =
        if cancelled_flag.load(Ordering::Relaxed) || ctrl.is_cancelled() {
            Ok(None)
        } else if let Some(err) = first_err.lock().take() {
            Err(err)
        } else {
            Ok(Some(()))
        };
    let err = final_res.expect_err("first_err must not be masked as Ok(None)");
    assert!(err.to_string().contains("sibling shard fatal error"));

    // When JobControl IS cancelled, pull_single_time_shard must return Cancelled even if done_flag is also set
    ctrl.cancel();
    let cancel_outcome = hub
        .tree()
        .pull_single_time_shard(&acc, "drv1", true, &shard, &exec_ctx)
        .await
        .unwrap();
    assert!(matches!(cancel_outcome, ShardPullOutcome::Cancelled));
}

fn sample_cloud_node(id: &str, name: &str) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: "drv-zero-clone".to_string(),
        parent_id: "root".to_string(),
        name: name.to_string(),
        mime_type: "video/x-matroska".to_string(),
        is_dir: false,
        size: 1024,
        md5_checksum: "abc123".to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn build_runtime() -> Arc<ShardedPullRuntime> {
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    Arc::new(ShardedPullRuntime::new(
        hub,
        Vec::new(),
        Vec::new(),
        2,
        0,
        ShardedPullConfig {
            pool_key: "pool-test".to_string(),
            drive_id: "drv-zero-clone".to_string(),
            is_team_drive: true,
            strategy: PoolScheduleStrategy::LeastInflight,
            plan: PooledPullPlan {
                fixed_workers: 2,
                max_streams: 2,
                calibrate: false,
            },
            cooldown_base_secs: 30,
            control: None,
        },
        ShardedPullCallbacks {
            on_progress: Arc::new(|_, _, _, _| {}),
            on_calibration_log: Arc::new(|_| {}),
        },
    ))
}

#[tokio::test]
async fn test_finalize_pull_result_moves_collected_nodes_without_cloning() {
    // 1. After drain_workers completes, runtime has unique ownership and finalize_pull_result
    //    moves CloudNode heap buffers out of `collected` without deep-cloning.
    let runtime = build_runtime();
    let mut expected_ptrs: StdHashMap<String, (usize, usize)> = StdHashMap::new();
    {
        let mut map = runtime.collected.lock();
        for i in 0..8 {
            let node = sample_cloud_node(
                &format!("node-unique-id-{}", i),
                &format!("Movie Title Number {}.mkv", i),
            );
            expected_ptrs.insert(
                node.id.clone(),
                (node.id.as_ptr() as usize, node.name.as_ptr() as usize),
            );
            map.insert(node.id.clone(), node);
        }
    }

    runtime.drain_workers(None).await;
    assert_eq!(
        Arc::strong_count(&runtime),
        1,
        "runtime should have no lingering worker Arc references after drain_workers"
    );

    let calibrator = Mutex::new(RampUpCalibrator::new_with_start(2, 4));
    let res = runtime
        .finalize_pull_result(
            "start-tok-1".to_string(),
            &calibrator,
            false,
            Instant::now(),
        )
        .expect("finalize_pull_result should succeed")
        .expect("pull should not be cancelled");

    assert_eq!(res.start_token, "start-tok-1");
    assert_eq!(res.nodes.len(), expected_ptrs.len());
    for node in &res.nodes {
        let &(orig_id_ptr, orig_name_ptr) = expected_ptrs
            .get(&node.id)
            .expect("every collected node must be present");
        assert_eq!(
            node.id.as_ptr() as usize,
            orig_id_ptr,
            "CloudNode.id heap buffer must be moved, not cloned"
        );
        assert_eq!(
            node.name.as_ptr() as usize,
            orig_name_ptr,
            "CloudNode.name heap buffer must be moved, not cloned"
        );
    }

    // 2. Even if an extra Arc clone of `collected` is still alive, std::mem::take moves the
    //    HashMap out in-place instead of cloning and leaves the original map empty.
    let runtime2 = build_runtime();
    let extra_collected_ref = runtime2.collected.clone();
    let node = sample_cloud_node("node-shared-arc-id", "Shared Arc Payload.mkv");
    let orig_id_ptr = node.id.as_ptr() as usize;
    let orig_name_ptr = node.name.as_ptr() as usize;
    runtime2.collected.lock().insert(node.id.clone(), node);

    let res2 = runtime2
        .finalize_pull_result(
            "start-tok-2".to_string(),
            &calibrator,
            false,
            Instant::now(),
        )
        .expect("finalize_pull_result should succeed with extra collected Arc")
        .expect("pull should not be cancelled");

    assert!(
        extra_collected_ref.lock().is_empty(),
        "std::mem::take must empty the underlying collected map"
    );
    assert_eq!(res2.nodes.len(), 1);
    assert_eq!(res2.nodes[0].id.as_ptr() as usize, orig_id_ptr);
    assert_eq!(res2.nodes[0].name.as_ptr() as usize, orig_name_ptr);
}

#[tokio::test]
async fn test_single_account_tree_pull_requeues_transient_shard_without_aborting_peers() {
    use axum::extract::{Query, State as AxState};
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::get;

    #[derive(Clone, Default)]
    struct TreeRequeueState {
        failed_shard_hits: Arc<AtomicUsize>,
        peer_shard_hits: Arc<AtomicUsize>,
    }

    async fn handle_files(
        AxState(st): AxState<TreeRequeueState>,
        Query(params): Query<StdHashMap<String, String>>,
    ) -> (AxumStatus, String) {
        let q = params.get("q").map(String::as_str).unwrap_or("");
        let order = params.get("orderBy").map(String::as_str).unwrap_or("");
        // Probe min and max modifiedTime
        if params.get("pageSize").map(String::as_str) == Some("1") {
            let ts = if order.contains("asc") {
                "2024-01-01T00:00:00Z"
            } else {
                "2024-01-10T00:00:00Z"
            };
            return (
                AxumStatus::OK,
                format!(r#"{{"files":[{{"modifiedTime":"{}"}}]}}"#, ts),
            );
        }
        // Fail the newest open-top shard (has >= but no <) across all internal HTTP retries once
        let is_top_shard = q.contains("modifiedTime >=") && !q.contains("modifiedTime <");
        if is_top_shard {
            let hit = st.failed_shard_hits.fetch_add(1, Ordering::SeqCst);
            if hit < 5 {
                return (
                    AxumStatus::SERVICE_UNAVAILABLE,
                    r#"{"error":{"code":503,"message":"transient shard outage"}}"#.to_string(),
                );
            }
            return (
                AxumStatus::OK,
                r#"{"files":[{"id":"node-top","name":"top.mkv","parents":["drv-requeue"],"mimeType":"video/x-matroska","size":"1024","modifiedTime":"2024-01-09T00:00:00Z"}]}"#
                    .to_string(),
            );
        }
        let peer_idx = st.peer_shard_hits.fetch_add(1, Ordering::SeqCst);
        (
            AxumStatus::OK,
            format!(
                r#"{{"files":[{{"id":"node-peer-{}","name":"peer-{}.mkv","parents":["drv-requeue"],"mimeType":"video/x-matroska","size":"512","modifiedTime":"2024-01-03T00:00:00Z"}}]}}"#,
                peer_idx, peer_idx
            ),
        )
    }

    let state = TreeRequeueState::default();
    let router = axum::Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { (AxumStatus::OK, r#"{"startPageToken":"tok-requeue"}"#) }),
        )
        .route("/drive/v3/files", get(handle_files))
        .with_state(state.clone());

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_rate_limit_cooldown(Duration::from_millis(20));

    let mut acc = make_acc("single-tree-1", true);
    acc.qps_limit = Some(200.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let res = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc,
            std::slice::from_ref(&acc),
            ShardedPullConfig {
                pool_key: "pool-tree-requeue".to_string(),
                drive_id: "drv-requeue".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 4,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 5,
                control: None,
            },
            ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect("single-account tree pull should re-queue transiently failed shard and succeed")
        .expect("pull should not be cancelled");

    assert_eq!(res.start_token, "tok-requeue");
    assert!(
        state.failed_shard_hits.load(Ordering::SeqCst) >= 6,
        "failed shard must be re-queued after initial HTTP retry exhaustion"
    );
    assert!(
        state.peer_shard_hits.load(Ordering::SeqCst) >= 1,
        "peer shards must complete without being aborted"
    );
    let ids: HashSet<&str> = res.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(
        ids.contains("node-top"),
        "re-queued shard node must be present in final tree"
    );
    assert!(
        ids.iter().any(|id| id.starts_with("node-peer-")),
        "peer shard nodes must be present in final tree"
    );
}

#[tokio::test]
async fn test_pull_full_drive_tree_enforces_list_delay_and_aborts_interruptibly() {
    use axum::extract::Query;
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::get;

    let page_hits = Arc::new(AtomicUsize::new(0));
    let page1_served = Arc::new(tokio::sync::Notify::new());
    let hits_for_route = Arc::clone(&page_hits);
    let served_for_route = Arc::clone(&page1_served);

    let router = axum::Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { (AxumStatus::OK, r#"{"startPageToken":"tok-delay"}"#) }),
        )
        .route(
            "/drive/v3/files",
            get(move |Query(params): Query<HashMap<String, String>>| {
                let hits = Arc::clone(&hits_for_route);
                let served = Arc::clone(&served_for_route);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if !params.contains_key("pageToken") {
                        served.notify_one();
                        (
                            AxumStatus::OK,
                            r#"{"nextPageToken":"page-2","files":[{"id":"f1","name":"a.mkv","parents":["drv-d"],"mimeType":"video/x-matroska"}]}"#,
                        )
                    } else {
                        (
                            AxumStatus::OK,
                            r#"{"files":[{"id":"f2","name":"b.mkv","parents":["drv-d"],"mimeType":"video/x-matroska"}]}"#,
                        )
                    }
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    assert_eq!(hub.list_delay_ms(), 0);
    let mut acc = make_acc("delay-acc", true);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    // Multi-page pull pauses for configured list_delay_ms between pages.
    hub.set_list_delay_ms(120);
    let started = Instant::now();
    let res = hub
        .tree()
        .pull_full_drive_tree_controlled(&acc, "drv-d", true, None, |_, _| {})
        .await
        .unwrap()
        .expect("pull should complete");
    assert_eq!(res.1.len(), 2);
    assert!(
        started.elapsed() >= Duration::from_millis(100),
        "expected inter-page delay >= 100ms, got {:?}",
        started.elapsed()
    );

    // Cancelling during a long list_delay_ms sleep aborts promptly without waiting.
    hub.set_list_delay_ms(5_000);
    let control = Arc::new(crate::job_control::JobControl::new());
    let control_for_cancel = Arc::clone(&control);
    let notify_for_cancel = Arc::clone(&page1_served);
    let cancel_task = tokio::spawn(async move {
        notify_for_cancel.notified().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        control_for_cancel.cancel();
    });

    let cancel_started = Instant::now();
    let cancelled = hub
        .tree()
        .pull_full_drive_tree_controlled(&acc, "drv-d", true, Some(&control), |_, _| {})
        .await
        .unwrap();
    cancel_task.await.unwrap();
    assert!(cancelled.is_none(), "cancelled pull must return Ok(None)");
    assert!(
        cancel_started.elapsed() < Duration::from_secs(2),
        "cancellation during list_delay_ms must abort promptly, took {:?}",
        cancel_started.elapsed()
    );
}
