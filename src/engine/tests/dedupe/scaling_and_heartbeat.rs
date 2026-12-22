use super::*;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_dedupe_large_tree_50k_nodes_500_dup_groups_linear_scaling() {
    let (_tmp_dir, _db, coord) = open_test_coordinator("test.db");
    let drive = make_drive_record("drv_bench", "acc", "BenchDrive", "1");

    let build_synthetic_tree = |dup_groups: usize, total_target_nodes: usize| -> Vec<CloudNode> {
        let mut nodes = Vec::with_capacity(total_target_nodes + 16);
        nodes.push(make_dir_node("drv_bench", "drv_bench", "", "BenchDrive", 0));

        // Duplicate directory groups (each has 2 duplicate show dirs + nested duplicate Season 1)
        for g in 0..dup_groups {
            let show_a = format!("show_{}_a", g);
            let show_b = format!("show_{}_b", g);
            let s1_a = format!("s1_{}_a", g);
            let s1_b = format!("s1_{}_b", g);
            for (id, pid, name, mt) in [
                (&show_a, "drv_bench", format!("Show_{:04}", g), 10i64),
                (&show_b, "drv_bench", format!("Show_{:04}", g), 20i64),
                (&s1_a, show_a.as_str(), "Season 1".to_string(), 10i64),
                (&s1_b, show_b.as_str(), "Season 1".to_string(), 20i64),
            ] {
                nodes.push(make_dir_node("drv_bench", id, pid, &name, mt));
            }
            // One unique file in each Season 1
            nodes.push(make_file_node(
                "drv_bench",
                &format!("f_{}_a", g),
                &s1_a,
                "E01.mkv",
                1024,
                "m1",
                10,
            ));
            nodes.push(make_file_node(
                "drv_bench",
                &format!("f_{}_b", g),
                &s1_b,
                "E02.mkv",
                1024,
                "m2",
                20,
            ));
        }

        // Nested empty folder chains (depth 3 each)
        let empty_chains = dup_groups / 2;
        for e in 0..empty_chains {
            let d1 = format!("emp1_{}", e);
            let d2 = format!("emp2_{}", e);
            let d3 = format!("emp3_{}", e);
            for (id, pid, name) in [
                (&d1, "drv_bench", format!("EmptyRoot_{:04}", e)),
                (&d2, d1.as_str(), "EmptyMid".to_string()),
                (&d3, d2.as_str(), "EmptyLeaf".to_string()),
            ] {
                nodes.push(make_dir_node("drv_bench", id, pid, &name, 10));
            }
        }

        // Fill remaining nodes with regular media files across healthy folders
        let mut idx = 0usize;
        while nodes.len() < total_target_nodes {
            let bucket = format!("lib_dir_{}", idx / 50);
            if idx.is_multiple_of(50) {
                nodes.push(make_dir_node(
                    "drv_bench",
                    &bucket,
                    "drv_bench",
                    &format!("Library_{:05}", idx / 50),
                    10,
                ));
            }
            nodes.push(make_file_node(
                "drv_bench",
                &format!("media_{}", idx),
                &bucket,
                &format!("Episode_{:05}.mkv", idx),
                4096,
                "ok",
                10,
            ));
            idx += 1;
        }
        nodes
    };

    let opts = DriveDedupeOptions {
        dry_run: true,
        ..Default::default()
    };

    // 10k nodes with 100 duplicate show groups (= 200 merged groups including cascaded Season 1)
    let nodes_10k = build_synthetic_tree(100, 10_000);
    let (rep_10k, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(Vec::new(), PoolScheduleStrategy::RoundRobin, 0),
            nodes_vec: nodes_10k,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();
    assert_eq!(rep_10k.dirs_merged, 200);
    assert_eq!(rep_10k.empty_dirs_trashed, 150);
    assert_eq!(rep_10k.remaining_duplicate_groups, 0);

    // 50k nodes with 500 duplicate show groups (= 1,000 merged groups including cascaded Season 1)
    let nodes_50k = build_synthetic_tree(500, 50_000);
    let (rep_50k, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(Vec::new(), PoolScheduleStrategy::RoundRobin, 0),
            nodes_vec: nodes_50k,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();
    assert_eq!(rep_50k.dirs_merged, 1000);
    assert_eq!(rep_50k.duplicate_dirs_trashed, 1000);
    assert_eq!(rep_50k.empty_dirs_trashed, 750);
    assert_eq!(rep_50k.remaining_duplicate_groups, 0);
    // Linear indexed implementation finishes 50k nodes + 1,000 merged groups in well under 5s even in debug mode
    assert!(
        rep_50k.duration_ms < 5_000,
        "50k-node dedupe dry-run took too long: {} ms (10k took {} ms)",
        rep_50k.duration_ms,
        rep_10k.duration_ms
    );
}

#[tokio::test(flavor = "current_thread")]
async fn test_dedupe_dry_run_50k_tree_does_not_starve_async_heartbeat() {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Instant;

    let (_tmp_dir, _db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_hb", "ReadOnlyHb", "rohb@test.local", true);
    let drive = make_drive_record("drv_hb", "acc_hb", "HeartbeatDrive", "100");

    let mk_dir = |id: &str, pid: &str, name: &str| make_dir_node("drv_hb", id, pid, name, 100);
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str| {
        make_file_node("drv_hb", id, pid, name, size, md5, 100)
    };

    let mut nodes = Vec::with_capacity(50_600);
    nodes.push(mk_dir("drv_hb", "", "HeartbeatDrive"));
    nodes.push(mk_dir("d_root", "drv_hb", "Library"));
    let groups = 100usize;
    let unique_files_per_group = 496usize;
    for g in 0..groups {
        let dir_a = format!("grp_{g}_a");
        let dir_b = format!("grp_{g}_b");
        let dir_name = format!("Show_{g:03}");
        nodes.push(mk_dir(&dir_a, "d_root", &dir_name));
        nodes.push(mk_dir(&dir_b, "d_root", &dir_name));
        nodes.push(mk_dir(&format!("empty_{g}"), &dir_a, "EmptySub"));
        nodes.push(mk_file(
            &format!("dup_{g}_a"),
            &dir_a,
            "episode_dup.mkv",
            4096,
            "md5_same",
        ));
        nodes.push(mk_file(
            &format!("dup_{g}_b"),
            &dir_b,
            "episode_dup.mkv",
            4096,
            "md5_same",
        ));
        nodes.push(mk_file(&format!("zero_{g}"), &dir_b, "broken.mkv", 0, ""));
        for f in 0..unique_files_per_group {
            let parent = if f % 2 == 0 { &dir_a } else { &dir_b };
            nodes.push(mk_file(
                &format!("f_{g}_{f}"),
                parent,
                &format!("ep_{f:03}.mkv"),
                2048 + f as i64,
                "md5_u",
            ));
        }
    }
    assert!(nodes.len() >= 50_000);

    let opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/".into(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };

    let ready = Arc::new(tokio::sync::Notify::new());
    let stop = Arc::new(tokio::sync::Notify::new());
    let tick_notify = Arc::new(tokio::sync::Notify::new());
    let ticks = Arc::new(AtomicUsize::new(0));
    let max_gap_ms = Arc::new(AtomicU64::new(0));
    let ready_bg = Arc::clone(&ready);
    let stop_bg = Arc::clone(&stop);
    let tick_notify_bg = Arc::clone(&tick_notify);
    let ticks_bg = Arc::clone(&ticks);
    let max_gap_bg = Arc::clone(&max_gap_ms);
    let heartbeat = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(15));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        ready_bg.notify_one();
        let mut last = Instant::now();
        loop {
            tokio::select! {
                biased;
                _ = stop_bg.notified() => break,
                _ = interval.tick() => {
                    let now = Instant::now();
                    let gap = now.duration_since(last).as_millis() as u64;
                    last = now;
                    ticks_bg.fetch_add(1, Ordering::Relaxed);
                    max_gap_bg.fetch_max(gap, Ordering::Relaxed);
                    tick_notify_bg.notify_waiters();
                }
            }
        }
    });

    // Wait for the probe task to register before kicking off the 50k-node dry-run.
    ready.notified().await;
    let ticks_before = ticks.load(Ordering::Relaxed);

    let (report, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(vec![acc], PoolScheduleStrategy::LeastInflight, 60),
            nodes_vec: nodes,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();

    while ticks.load(Ordering::Relaxed) <= ticks_before {
        let notified = tick_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if ticks.load(Ordering::Relaxed) > ticks_before {
            break;
        }
        notified.await;
    }

    stop.notify_one();
    heartbeat.await.unwrap();
    let ticks_during = ticks.load(Ordering::Relaxed).saturating_sub(ticks_before);

    assert!(
        ticks_during >= 1,
        "concurrent async heartbeat must continue ticking during 50k-node dry_run (ticks_during={ticks_during})"
    );
    assert!(
        max_gap_ms.load(Ordering::Relaxed) < 600,
        "concurrent async heartbeat gap too high ({} ms) during 50k-node dry_run",
        max_gap_ms.load(Ordering::Relaxed)
    );
    assert_eq!(report.dirs_merged, groups);
    assert_eq!(report.duplicate_dirs_trashed, groups);
    assert_eq!(report.identical_files_trashed, groups);
    assert_eq!(report.zero_byte_files_trashed, groups);
    assert_eq!(report.empty_dirs_trashed, groups);
    assert_eq!(report.remaining_duplicate_groups, 0);
}
