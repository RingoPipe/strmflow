mod common;

use axum::http::StatusCode;
use chrono::Utc;
use common::{MockResponse, TestHarness};
use metrics_exporter_prometheus::PrometheusHandle;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use strmflow::engine::{
    renew_drive_watch_channel, try_renew_drive_watch_channel, JobControl, WatchRenewalOutcome,
};
use strmflow::metrics::{drain_join_set, install_prometheus_recorder, reap_join_set_finished};
use strmflow::models::{CloudStatusRule, DuplicateStrmPolicy, SyncTriggerMode};
use tokio::sync::Notify;

fn parse_counter(snapshot: &str, metric_prefix: &str) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

async fn verify_join_set_panic_metrics(handle: &PrometheusHandle) {
    let h = TestHarness::new().await;
    let sched_key = r#"strmflow_background_task_panics_total{pool="scheduled"}"#;
    let webhook_key = r#"strmflow_background_task_panics_total{pool="webhook"}"#;

    let before_sched = parse_counter(&handle.render(), sched_key);
    let mut sched_tasks = tokio::task::JoinSet::new();
    let done = Arc::new(Notify::new());
    let done_c = Arc::clone(&done);
    sched_tasks.spawn(async move {
        done_c.notify_one();
    });
    sched_tasks.spawn(async {
        panic!("isolated reap panic");
    });
    done.notified().await;

    let mut reaped = 0usize;
    tokio::time::timeout(Duration::from_secs(2), async {
        while !sched_tasks.is_empty() {
            reaped += reap_join_set_finished(&mut sched_tasks, "scheduled", Some(&h.coord));
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("scheduled tasks should finish");

    assert_eq!(reaped, 1);
    assert_eq!(parse_counter(&handle.render(), sched_key), before_sched + 1);

    let before_webhook = parse_counter(&handle.render(), webhook_key);
    let mut webhook_tasks = tokio::task::JoinSet::new();
    webhook_tasks.spawn(async {
        panic!("isolated drain panic");
    });
    assert!(
        drain_join_set(
            &mut webhook_tasks,
            Duration::from_secs(2),
            "webhook",
            Some(&h.coord),
        )
        .await
    );
    let after_webhook = parse_counter(&handle.render(), webhook_key);
    assert_eq!(after_webhook, before_webhook + 1);

    // Cooperative timeout abort must not increment the panic counter.
    let mut stalled = tokio::task::JoinSet::new();
    stalled.spawn(async {
        std::future::pending::<()>().await;
    });
    assert!(
        !drain_join_set(
            &mut stalled,
            Duration::from_millis(50),
            "webhook",
            Some(&h.coord),
        )
        .await
    );
    assert_eq!(parse_counter(&handle.render(), webhook_key), after_webhook);
}

async fn verify_watch_renewal_metrics(handle: &PrometheusHandle) {
    let err_key = r#"strmflow_watch_renewals_total{outcome="error"}"#;
    let ok_key = r#"strmflow_watch_renewals_total{outcome="renewed"}"#;

    let h = TestHarness::new().await;
    h.seed_account("acc_w").await;
    let mut drv = h.seed_drive("drv_w", "acc_w", "tok_1").await;
    drv.watch_channel_id = "ch_old".into();
    drv.watch_resource_id = "res_old".into();
    drv.watch_expiration = Some((Utc::now().timestamp() + 3600) * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let err_0 = parse_counter(&handle.render(), err_key);
    assert!(
        !renew_drive_watch_channel(
            &h.coord,
            "drv_missing",
            "https://public.example.com",
            "/gd-webhook",
            "sec",
        )
        .await
    );
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    h.mock.push_watch(MockResponse::err(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"error": {"message": "watch failed"}}),
    ));
    assert!(try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);

    let future_exp = (Utc::now().timestamp() + 7 * 24 * 3600) * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_new",
        "expiration": future_exp.to_string(),
    })));
    let ok_0 = parse_counter(&handle.render(), ok_key);
    let outcome = try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .expect("renewal should succeed");
    assert_eq!(outcome, WatchRenewalOutcome::Renewed);
    assert_eq!(parse_counter(&handle.render(), ok_key), ok_0 + 1);

    // Calling again outside the renewal window skips without incrementing either counter.
    let skipped = try_renew_drive_watch_channel(
        &h.coord,
        "drv_w",
        "https://public.example.com",
        "/gd-webhook",
        "sec",
    )
    .await
    .expect("skip should succeed");
    assert_eq!(skipped, WatchRenewalOutcome::Skipped);
    assert_eq!(parse_counter(&handle.render(), ok_key), ok_0 + 1);
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);
}

async fn verify_incremental_sync_metrics(handle: &PrometheusHandle) {
    let err_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="error"}"#;
    let cancel_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="cancelled"}"#;

    let h = TestHarness::new().await;
    let err_0 = parse_counter(&handle.render(), err_key);
    assert!(h
        .coord
        .run_drive_incremental_sync("missing_drive", "ManualIncremental", false)
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    // Dry-run early failure must not increment production counter.
    assert!(h
        .coord
        .run_drive_incremental_sync("missing_drive", "ManualIncremental", true)
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 1);

    // Cancelled before start records outcome="cancelled".
    let ctrl = JobControl::new();
    ctrl.cancel();
    let cancel_0 = parse_counter(&handle.render(), cancel_key);
    assert!(h
        .coord
        .run_drive_incremental_sync_with_control(
            "missing_drive",
            "ManualIncremental",
            false,
            Some(&ctrl),
        )
        .await
        .is_err());
    assert_eq!(parse_counter(&handle.render(), cancel_key), cancel_0 + 1);

    // Mount guard early return records outcome="error".
    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_bad".into(),
        name: "MissingSentinel".into(),
        enabled: true,
        sign_file: h
            .temp_dir
            .path()
            .join("no_such_sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    h.seed_account("acc_inc").await;
    let mut drv = h.seed_drive("drv_inc", "acc_inc", "tok_inc").await;
    drv.total_nodes = 1;
    h.db.upsert_drive(&drv).await.unwrap();
    let mut task = h.seed_task("task_inc", "drv_inc", "/").await;
    task.mount_check_group_id = "mg_bad".into();
    h.db.upsert_task(&task).await.unwrap();

    let reports = h
        .coord
        .run_drive_incremental_sync("drv_inc", "ManualIncremental", false)
        .await
        .expect("mount guard returns Ok with error report");
    assert!(!reports.is_empty() && !reports[0].errors.is_empty());
    assert_eq!(parse_counter(&handle.render(), err_key), err_0 + 2);
}

async fn verify_full_sync_outer_boundary_metrics(handle: &PrometheusHandle) {
    let tree_err_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="error"}"#;
    let tree_cancel_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="cancelled"}"#;
    let tree_ok_key = r#"strmflow_sync_runs_total{mode="full_tree",outcome="success"}"#;
    let local_err_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="error"}"#;
    let local_ok_key = r#"strmflow_sync_runs_total{mode="full_local",outcome="success"}"#;

    let h = TestHarness::new().await;
    // Keep mount_dir outside TestHarness data_dir so local-root security validation accepts it.
    let mount_tmp = tempfile::TempDir::new().unwrap();
    let mount_dir = mount_tmp.path().join("mount_full");
    std::fs::create_dir_all(&mount_dir).unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_full_bad".into(),
        name: "MissingFullSentinel".into(),
        enabled: true,
        sign_file: h
            .temp_dir
            .path()
            .join("missing_full_sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    h.db.save_config(&cfg).await.unwrap();

    // Pre-cancelled parent_ctrl before get_task records outcome="cancelled" and never "success".
    let cancel_ctrl = JobControl::new();
    cancel_ctrl.cancel();
    let tree_cancel_0 = parse_counter(&handle.render(), tree_cancel_key);
    let tree_ok_0 = parse_counter(&handle.render(), tree_ok_key);
    assert!(h
        .coord
        .run_task_full_sync_with_policy_and_control(
            "missing_task",
            SyncTriggerMode::FullTree,
            false,
            false,
            DuplicateStrmPolicy::Skip,
            Some(&cancel_ctrl),
        )
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_cancel_key),
        tree_cancel_0 + 1
    );
    assert_eq!(parse_counter(&handle.render(), tree_ok_key), tree_ok_0);

    // Missing task in run_task_full_sync_with_policy_and_control records outcome="error".
    let tree_err_0 = parse_counter(&handle.render(), tree_err_key);
    assert!(h
        .coord
        .run_task_full_sync("missing_task", SyncTriggerMode::FullTree, false, false)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_err_key),
        tree_err_0 + 1
    );

    // Dry-run missing task must not increment production counter.
    assert!(h
        .coord
        .run_task_full_sync("missing_task", SyncTriggerMode::FullTree, false, true)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), tree_err_key),
        tree_err_0 + 1
    );

    // Mount guard failure inside run_task_full_sync_core records full_local outcome="error".
    let mut bad_mount_task = h.seed_task("task_bad_mount", "", "/").await;
    bad_mount_task.local_mount_root = mount_dir.to_string_lossy().to_string();
    bad_mount_task.mount_check_group_id = "mg_full_bad".into();
    h.db.upsert_task(&bad_mount_task).await.unwrap();

    let local_err_0 = parse_counter(&handle.render(), local_err_key);
    assert!(h
        .coord
        .run_task_full_sync("task_bad_mount", SyncTriggerMode::FullLocal, false, false)
        .await
        .is_err());
    assert_eq!(
        parse_counter(&handle.render(), local_err_key),
        local_err_0 + 1
    );

    // Successful FullLocal sync through outer entrypoint increments success exactly once.
    let mut ok_task = h.seed_task("task_ok_local", "", "/").await;
    ok_task.local_mount_root = mount_dir.to_string_lossy().to_string();
    h.db.upsert_task(&ok_task).await.unwrap();

    let local_ok_0 = parse_counter(&handle.render(), local_ok_key);
    let stats = h
        .coord
        .run_task_full_sync("task_ok_local", SyncTriggerMode::FullLocal, false, false)
        .await
        .expect("healthy full local sync should succeed");
    assert!(stats.errors.is_empty());
    assert_eq!(
        parse_counter(&handle.render(), local_ok_key),
        local_ok_0 + 1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_exact_prometheus_counters_across_background_and_sync_boundaries() {
    let handle = install_prometheus_recorder().expect("install prometheus recorder");

    verify_join_set_panic_metrics(&handle).await;
    verify_watch_renewal_metrics(&handle).await;
    verify_incremental_sync_metrics(&handle).await;
    verify_full_sync_outer_boundary_metrics(&handle).await;
}
