use super::helpers::*;
use crate::gdrive::*;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn make_pool_accounts(count: usize) -> Vec<GoogleAccount> {
    (0..count)
        .map(|i| {
            let mut acc = make_acc(&format!("stress-acc-{:03}", i), false);
            // High per-account QPS so rate-slot pacing exercises lock acquisition without sleeping
            acc.qps_limit = Some(500.0);
            // Realistic PEM-sized key payload to reflect real GoogleAccount clone cost
            acc.sa_private_key = "K".repeat(1700);
            acc
        })
        .collect()
}

/// High-concurrency stress test with 256+ workers running selection, rate-slot checks,
/// cached token lookups, URL construction, client fetches, AccountCallGuard completion,
/// and concurrent `reconfigure` (including invalid configs that must roll back cleanly).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn test_hub_high_concurrency_stress_with_concurrent_reconfigure() {
    const WORKERS: usize = 288;
    const ITERS_PER_WORKER: usize = 40;
    const ACCOUNT_COUNT: usize = 32;

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    let accounts = Arc::new(make_pool_accounts(ACCOUNT_COUNT));
    for acc in accounts.iter() {
        hub.seed_test_access_token(&acc.id, &format!("tok-{}", acc.id));
    }

    let stop_reconfig = Arc::new(AtomicBool::new(false));
    let reconfig_ok = Arc::new(AtomicUsize::new(0));
    let reconfig_err = Arc::new(AtomicUsize::new(0));

    // Background reconfigurer toggling proxy_url, qps_limit, and invalid proxy URLs
    let reconfig_hub = hub.clone();
    let stop_flag = stop_reconfig.clone();
    let ok_cnt = reconfig_ok.clone();
    let err_cnt = reconfig_err.clone();
    let reconfig_handle = tokio::task::spawn_blocking(move || {
        let mut step = 0usize;
        while !stop_flag.load(Ordering::Relaxed) {
            match step % 3 {
                0 => {
                    reconfig_hub
                        .reconfigure("http://127.0.0.1:18080", 400.0, false, &[])
                        .expect("valid proxy reconfigure should succeed");
                    ok_cnt.fetch_add(1, Ordering::Relaxed);
                }
                1 => {
                    // Invalid proxy under block_private_outbound=true must fail and preserve state
                    let res = reconfig_hub.reconfigure("http://127.0.0.1:18081", 1.0, true, &[]);
                    assert!(
                        res.is_err(),
                        "private proxy with block_private_outbound=true must fail"
                    );
                    err_cnt.fetch_add(1, Ordering::Relaxed);
                }
                _ => {
                    reconfig_hub
                        .reconfigure("", 500.0, false, &[])
                        .expect("clearing proxy should succeed");
                    ok_cnt.fetch_add(1, Ordering::Relaxed);
                }
            }
            step += 1;
            std::thread::sleep(Duration::from_millis(2));
        }
    });

    let completed_ops = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(WORKERS);
    for worker_id in 0..WORKERS {
        let hub = hub.clone();
        let accounts = accounts.clone();
        let completed_ops = completed_ops.clone();
        handles.push(tokio::spawn(async move {
            let empty = HashSet::new();
            let strategy = match worker_id % 3 {
                0 => PoolScheduleStrategy::LeastInflight,
                1 => PoolScheduleStrategy::RoundRobin,
                _ => PoolScheduleStrategy::Failover,
            };
            for iter in 0..ITERS_PER_WORKER {
                let acc = hub
                    .pool()
                    .select_from_pool(
                        "stress-pool",
                        strategy,
                        &accounts,
                        "drv-stress",
                        &empty,
                        false,
                    )
                    .expect("healthy account must be selected");
                let guard = hub.pool().begin_account_call(&acc.id);
                let url = hub.inner.drive_v3_url("/files");
                assert!(url.ends_with("/drive/v3/files"));
                let _oauth = hub.inner.oauth_url("/token");
                let _client = hub.get_client();
                let _transfer = hub.get_transfer_client();
                let tok = hub
                    .auth()
                    .get_access_token(&acc, false)
                    .await
                    .expect("seeded token must resolve from cache");
                assert!(tok.starts_with("tok-"));
                hub.inner.acquire_rate_slot_for(&acc).await;

                if iter % 19 == 0 {
                    // Exercise aborted drop path occasionally
                    drop(guard);
                } else {
                    guard.mark_success();
                }
                completed_ops.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }

    for h in handles {
        tokio::time::timeout(Duration::from_secs(30), h)
            .await
            .expect("worker timed out (possible deadlock)")
            .expect("worker panicked");
    }

    stop_reconfig.store(true, Ordering::Relaxed);
    tokio::time::timeout(Duration::from_secs(10), reconfig_handle)
        .await
        .expect("reconfigure task timed out")
        .expect("reconfigure task panicked");

    assert_eq!(
        completed_ops.load(Ordering::Relaxed),
        WORKERS * ITERS_PER_WORKER
    );
    assert!(
        reconfig_ok.load(Ordering::Relaxed) >= 1,
        "at least one valid reconfigure should have executed"
    );

    // Every AccountCallGuard must have balanced inflight back to 0
    let snaps = hub.pool().get_account_health_snapshots(&accounts);
    let total_inflight: usize = snaps.iter().map(|s| s.inflight).sum();
    let total_requests: u64 = snaps.iter().map(|s| s.total_requests).sum();
    assert_eq!(total_inflight, 0, "all inflight guards must be released");
    assert!(
        total_requests > 0,
        "health stats must record completed calls"
    );
}

#[test]
fn test_reconfigure_error_preserves_previous_transport_policy_and_qps() {
    let hub = GoogleDriveHub::new_with_policy("http://127.0.0.1:18080", 12.5, false, &[]).unwrap();

    // Failing reconfigure (private proxy rejected when block_private_outbound=true) must not mutate state
    let err = hub
        .reconfigure("http://127.0.0.1:19999", 99.0, true, &[])
        .expect_err("private proxy should fail when block_private_outbound=true");
    assert!(err.to_string().contains("无效的 Google 代理地址"));

    assert_eq!(
        hub.inner.transport.read().proxy_url,
        "http://127.0.0.1:18080"
    );
    assert_eq!(
        f64::from_bits(hub.inner.qps_limit.load(Ordering::Acquire)),
        12.5
    );
    // Outbound policy must still allow private proxy (not flipped to true)
    assert!(hub
        .inner
        .outbound_policy
        .read()
        .validate_proxy_url("http://127.0.0.1:18080")
        .is_ok());

    // Malformed proxy URL must also fail without mutating existing state
    let err2 = hub
        .reconfigure("://not-a-valid-proxy", 42.0, true, &[])
        .expect_err("malformed proxy URL must fail");
    assert!(err2.to_string().contains("无效的 Google 代理地址"));
    assert_eq!(
        hub.inner.transport.read().proxy_url,
        "http://127.0.0.1:18080"
    );
    assert_eq!(
        f64::from_bits(hub.inner.qps_limit.load(Ordering::Acquire)),
        12.5
    );
}

#[test]
fn test_select_and_begin_from_pool_fuses_selection_and_inflight_tracking() {
    let hub = GoogleDriveHub::new("", 10.0).unwrap();
    let accounts = vec![make_acc("f1", false), make_acc("f2", false)];
    let empty = HashSet::new();

    let crate::gdrive::pool::PoolBeginOutcome::Ready(idx1, guard1) =
        hub.pool().select_and_begin_from_pool(
            "fused-pool",
            PoolScheduleStrategy::LeastInflight,
            &accounts,
            "drv-1",
            &empty,
            false,
        )
    else {
        panic!("first selection should succeed");
    };
    assert_eq!(accounts[idx1].id, "f1");

    // Because inflight was atomically incremented, second LeastInflight picks f2
    let crate::gdrive::pool::PoolBeginOutcome::Ready(idx2, guard2) =
        hub.pool().select_and_begin_from_pool(
            "fused-pool",
            PoolScheduleStrategy::LeastInflight,
            &accounts,
            "drv-1",
            &empty,
            false,
        )
    else {
        panic!("second selection should succeed");
    };
    assert_eq!(accounts[idx2].id, "f2");

    let snaps = hub.pool().get_account_health_snapshots(&accounts);
    assert_eq!(snaps.iter().map(|s| s.inflight).sum::<usize>(), 2);

    guard1.mark_success();
    drop(guard2);

    let snaps_after = hub.pool().get_account_health_snapshots(&accounts);
    assert_eq!(snaps_after.iter().map(|s| s.inflight).sum::<usize>(), 0);
    assert_eq!(
        snaps_after
            .iter()
            .find(|s| s.account_id == "f1")
            .unwrap()
            .total_requests,
        1
    );
    assert_eq!(
        snaps_after
            .iter()
            .find(|s| s.account_id == "f2")
            .unwrap()
            .total_requests,
        0
    );
}

#[tokio::test]
async fn test_concurrent_pool_cancellation_releases_all_inflight_guards() {
    let hub = GoogleDriveHub::new("", 0.2).unwrap();
    let mut accounts = Vec::with_capacity(4);
    for idx in 0..4 {
        let mut acc = make_acc(&format!("cancel-pool-{}", idx), false);
        acc.qps_limit = Some(0.2);
        // Consume initial burst slot so subsequent callers park on rate-slot wait.
        assert!(hub
            .inner
            .acquire_rate_slot_for_controlled(&acc, None)
            .await
            .is_ok());
        accounts.push(acc);
    }

    let ctrl = Arc::new(crate::job_control::JobControl::new());
    let entered = Arc::new(tokio::sync::Barrier::new(17));
    let mut handles = Vec::with_capacity(16);
    for worker in 0..16 {
        let hub = hub.clone();
        let acc = accounts[worker % accounts.len()].clone();
        let ctrl = ctrl.clone();
        let entered = entered.clone();
        handles.push(tokio::spawn(async move {
            let _guard = hub.pool().begin_account_call(&acc.id);
            entered.wait().await;
            let res = hub
                .inner
                .acquire_rate_slot_for_controlled(
                    &acc,
                    Some(RequestAbortCtx::from_control(Some(&ctrl))),
                )
                .await;
            assert_eq!(res, Err(AbortReason::UserCancelled));
        }));
    }

    // All 16 workers hold inflight guards before cancellation fires.
    tokio::time::timeout(Duration::from_secs(2), entered.wait())
        .await
        .expect("all workers should enter inflight section");
    let peak_inflight: usize = hub
        .pool()
        .get_account_health_snapshots(&accounts)
        .iter()
        .map(|s| s.inflight)
        .sum();
    assert_eq!(peak_inflight, 16);

    ctrl.cancel();
    for h in handles {
        tokio::time::timeout(Duration::from_secs(2), h)
            .await
            .expect("cancelled worker must exit promptly")
            .expect("cancelled worker must not panic");
    }

    let final_inflight: usize = hub
        .pool()
        .get_account_health_snapshots(&accounts)
        .iter()
        .map(|s| s.inflight)
        .sum();
    assert_eq!(
        final_inflight, 0,
        "all inflight guards must be released after concurrent cancellation"
    );
}

/// Reproducible warm-path contention benchmark (256 concurrent workers + concurrent reconfigure).
/// Run with:
/// `cargo test --locked --lib gdrive::tests::concurrency::bench_hub_warm_path_contention -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore]
async fn bench_hub_warm_path_contention() {
    const WORKERS: usize = 256;
    const ITERS_PER_WORKER: usize = 200;
    const ACCOUNT_COUNT: usize = 32;

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    let accounts = Arc::new(make_pool_accounts(ACCOUNT_COUNT));
    for acc in accounts.iter() {
        hub.seed_test_access_token(&acc.id, &format!("tok-{}", acc.id));
    }

    let stop_reconfig = Arc::new(AtomicBool::new(false));
    let reconfig_count = Arc::new(AtomicUsize::new(0));
    let reconfig_hub = hub.clone();
    let stop_flag = stop_reconfig.clone();
    let reconfig_cnt = reconfig_count.clone();
    let reconfig_handle = tokio::task::spawn_blocking(move || {
        let mut toggle = false;
        while !stop_flag.load(Ordering::Relaxed) {
            let proxy = if toggle { "http://127.0.0.1:18080" } else { "" };
            toggle = !toggle;
            reconfig_hub
                .reconfigure(proxy, 500.0, false, &[])
                .expect("reconfigure should succeed");
            reconfig_cnt.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let bench_start = Instant::now();
    let mut handles = Vec::with_capacity(WORKERS);
    for _ in 0..WORKERS {
        let hub = hub.clone();
        let accounts = accounts.clone();
        handles.push(tokio::spawn(async move {
            let empty = HashSet::new();
            let mut latencies_us = Vec::with_capacity(ITERS_PER_WORKER);
            for _ in 0..ITERS_PER_WORKER {
                let t0 = Instant::now();
                let crate::gdrive::pool::PoolBeginOutcome::Ready(idx, guard) =
                    hub.pool().select_and_begin_from_pool(
                        "bench-pool",
                        PoolScheduleStrategy::LeastInflight,
                        &accounts,
                        "drv-bench",
                        &empty,
                        false,
                    )
                else {
                    panic!("benchmark pool selection should succeed");
                };
                let acc = &accounts[idx];
                let _url = hub.inner.drive_v3_url("/files");
                let _client = hub.get_client();
                let _tok = hub.auth().get_access_token(acc, false).await.unwrap();
                guard.mark_success();
                latencies_us.push(t0.elapsed().as_micros() as u64);
            }
            latencies_us
        }));
    }

    let mut all_latencies = Vec::with_capacity(WORKERS * ITERS_PER_WORKER);
    for h in handles {
        all_latencies.extend(h.await.unwrap());
    }
    let total_elapsed = bench_start.elapsed();
    stop_reconfig.store(true, Ordering::Relaxed);
    reconfig_handle.await.unwrap();

    all_latencies.sort_unstable();
    let n = all_latencies.len();
    let mean_us = all_latencies.iter().sum::<u64>() as f64 / n as f64;
    let p50_us = all_latencies[n / 2];
    let p95_us = all_latencies[(n * 95) / 100];
    let p99_us = all_latencies[(n * 99) / 100];
    let max_us = *all_latencies.last().unwrap();
    let ops_per_sec = n as f64 / total_elapsed.as_secs_f64();

    println!(
        "[BENCH] ops={} workers={} reconfigures={} elapsed_ms={:.1} throughput={:.0} ops/s mean={:.1}us p50={}us p95={}us p99={}us max={}us",
        n,
        WORKERS,
        reconfig_count.load(Ordering::Relaxed),
        total_elapsed.as_secs_f64() * 1000.0,
        ops_per_sec,
        mean_us,
        p50_us,
        p95_us,
        p99_us,
        max_us
    );
}
