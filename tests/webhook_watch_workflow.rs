mod common;

use chrono::Utc;
use common::{MockResponse, TestHarness};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{
    build_router, ApiState, LoginRateLimiter, LOGIN_VERIFY_CONCURRENCY,
    SYNC_ALL_INCREMENTAL_CONCURRENCY, WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::engine::renew_expiring_watch_channels;
use strmflow::models::{WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode};
use strmflow::workflow::{dispatch_internal_event, execute_workflow, tick_cron_workflows};

#[tokio::test]
async fn test_gd_webhook_validation_handshake_debounce_coalescing_and_dirty_reloop() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    let mut drv = h.seed_drive("drv_wh", "acc1", "tok_0").await;
    drv.watch_channel_id = "ch_live".to_string();
    drv.watch_resource_id = "res_live".to_string();
    h.db.upsert_drive(&drv).await.unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.gd_webhook_secret = "topsecret".to_string();
    cfg.server.debounce_seconds = 1;
    h.db.save_config(&cfg).await.unwrap();

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = ApiState {
        coord: h.coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: strmflow::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: strmflow::metrics::MetricsRuntimeOverrides::default(),
        import_root: h.temp_dir.path().to_path_buf(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::BLOCKING_FS_CONCURRENCY,
        )),
        shutdown_rx,
    };

    let app = build_router(api_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let webhook_url = format!("http://{}/gd-webhook", addr);
    let client = reqwest::Client::new();

    // 1. Invalid secret -> 403 Forbidden.
    let resp = client
        .post(&webhook_url)
        .header("x-goog-channel-id", "ch_live")
        .header("x-goog-channel-token", "wrong_secret")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);

    // 2. Unknown channel -> 204 No Content.
    let resp = client
        .post(&webhook_url)
        .header("x-goog-channel-id", "ch_unknown")
        .header("x-goog-channel-token", "topsecret")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);

    // 3. Handshake `sync` -> 200 OK without triggering incremental sync.
    let resp = client
        .post(&webhook_url)
        .header("x-goog-channel-id", "ch_live")
        .header("x-goog-channel-token", "topsecret")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    assert_eq!(h.mock.count_requests("/drive/v3/changes"), 0);

    // 4. Burst coalescing: send 4 change notifications within 150ms -> single incremental sync.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_burst",
        "changes": []
    })));
    for _ in 0..4 {
        let r = client
            .post(&webhook_url)
            .header("x-goog-channel-id", "ch_live")
            .header("x-goog-channel-token", "topsecret")
            .header("x-goog-resource-state", "change")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), reqwest::StatusCode::OK);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    // Wait for debounce window (1s) + sync completion.
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if h.db
                .get_drive("drv_wh")
                .await
                .unwrap()
                .unwrap()
                .start_page_token
                == "tok_burst"
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("coalesced burst should run incremental sync and advance token");
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes"),
        1,
        "4 rapid webhooks within debounce window must coalesce into exactly 1 sync"
    );

    // 5. Dirty re-loop: while sync #2 is in-flight, another webhook arrives -> marks dirty ->
    // triggers sync #3 automatically after sync #2 completes.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_reloop_1",
        "changes": []
    })));
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_reloop_2",
        "changes": []
    })));
    let (arrived, proceed) = h.mock.set_changes_gate(2);

    let r1 = client
        .post(&webhook_url)
        .header("x-goog-channel-id", "ch_live")
        .header("x-goog-channel-token", "topsecret")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), reqwest::StatusCode::OK);

    // Wait until sync #2 is actively executing against the mock server.
    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("sync #2 should reach mock /drive/v3/changes");

    // Send another webhook while sync #2 is in-flight to set `dirty = true`.
    let r2 = client
        .post(&webhook_url)
        .header("x-goog-channel-id", "ch_live")
        .header("x-goog-channel-token", "topsecret")
        .header("x-goog-resource-state", "change")
        .send()
        .await
        .unwrap();
    assert_eq!(r2.status(), reqwest::StatusCode::OK);
    proceed.notify_one();

    // Wait for dirty re-loop (sync #3) to complete and persist `tok_reloop_2`.
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if h.db
                .get_drive("drv_wh")
                .await
                .unwrap()
                .unwrap()
                .start_page_token
                == "tok_reloop_2"
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("dirty re-loop should trigger follow-up incremental sync");
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes"),
        3,
        "dirty re-loop must run sync #2 followed by sync #3"
    );
}

#[tokio::test]
async fn test_watch_renewal_persists_new_channel_before_stopping_old_and_handles_failure() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://strm.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "watch_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_watch", "acc1", "tok_watch").await;
    drv.watch_channel_id = "old_ch_1".to_string();
    drv.watch_resource_id = "old_res_1".to_string();
    drv.watch_expiration = Some(now_ms + 2 * 3600 * 1000); // expires in 2h (< 24h window)
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "new_res_999",
        "expiration": new_exp_ms.to_string()
    })));

    // Assert INSIDE POST /drive/v3/channels/stop that the new channel was ALREADY persisted!
    let db_check = h.db.clone();
    let persisted_before_stop = Arc::new(AtomicBool::new(false));
    let persisted_flag = persisted_before_stop.clone();
    h.mock.set_on_stop_hook(move || {
        let db_check = db_check.clone();
        let persisted_flag = persisted_flag.clone();
        async move {
            if let Ok(Some(d)) = db_check.get_drive("drv_watch").await {
                if d.watch_channel_id != "old_ch_1" && d.watch_resource_id == "new_res_999" {
                    persisted_flag.store(true, Ordering::SeqCst);
                }
            }
        }
    });

    let renewed = renew_expiring_watch_channels(&h.coord).await;
    assert_eq!(renewed, 1, "expiring watch channel must be renewed");

    let reqs = h.mock.recorded_requests();
    let watch_idx = reqs
        .iter()
        .position(|r| r.path == "/drive/v3/changes/watch")
        .expect("changes/watch must be called");
    let stop_idx = reqs
        .iter()
        .position(|r| r.path == "/drive/v3/channels/stop")
        .expect("channels/stop must be called");
    assert!(
        watch_idx < stop_idx,
        "register_watch_channel must execute BEFORE stop_watch_channel"
    );
    assert!(
        persisted_before_stop.load(Ordering::SeqCst),
        "new watch channel must be persisted to SQLite BEFORE stop_watch_channel is called"
    );
    let stop_body = reqs[stop_idx].body.as_ref().unwrap();
    assert_eq!(stop_body["id"], "old_ch_1");
    assert_eq!(stop_body["resourceId"], "old_res_1");

    // Failure path: if register_watch_channel fails, stop_watch_channel MUST NOT be called
    // and the existing watch channel must remain persisted.
    h.mock.clear_requests();
    let mut drv_fail = h.seed_drive("drv_watch_fail", "acc1", "tok_wf").await;
    drv_fail.watch_channel_id = "keep_ch".to_string();
    drv_fail.watch_resource_id = "keep_res".to_string();
    drv_fail.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_fail).await.unwrap();

    h.mock.push_watch(MockResponse::err(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "error": { "code": 500, "message": "temporary watch outage" } }),
    ));

    let renewed_fail = renew_expiring_watch_channels(&h.coord).await;
    assert_eq!(renewed_fail, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/channels/stop"),
        0,
        "failed watch registration must NOT stop the old channel"
    );
    let kept = h.db.get_drive("drv_watch_fail").await.unwrap().unwrap();
    assert_eq!(kept.watch_channel_id, "keep_ch");
    assert_eq!(kept.watch_resource_id, "keep_res");
}

#[tokio::test]
async fn test_workflow_reentrancy_error_policy_stop_event_dispatch_and_cron_tick() {
    let h = TestHarness::new().await;

    // 1. Re-entrancy guard (try_mark_workflow_running / WfRunGuard)
    let simple_wf = WorkflowDefinition {
        id: "wf_re".to_string(),
        name: "ReentrancyWF".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![WorkflowNode {
            id: "t1".to_string(),
            kind: "trigger_manual".to_string(),
            label: "Manual".to_string(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    assert!(h.coord.try_mark_workflow_running("wf_re"));
    assert!(
        !h.coord.try_mark_workflow_running("wf_re"),
        "second concurrent mark for same workflow must fail"
    );
    let blocked = execute_workflow(&h.coord, &simple_wf, "Manual", vec![], json!({})).await;
    assert!(
        blocked.is_err(),
        "execute_workflow must reject concurrent self-re-entry"
    );
    h.coord.unmark_workflow_running("wf_re");
    let ok_run = execute_workflow(&h.coord, &simple_wf, "Manual", vec![], json!({}))
        .await
        .expect("workflow should run after guard is released");
    assert_eq!(ok_run.status, "success");
    // WfRunGuard must have released the lock on completion.
    assert!(h.coord.try_mark_workflow_running("wf_re"));
    h.coord.unmark_workflow_running("wf_re");

    // 2. WorkflowErrorPolicy::Stop marks outgoing edges Inactive and skips downstream nodes,
    //    whereas WorkflowErrorPolicy::Continue allows downstream nodes to execute.
    let make_error_wf = |id: &str, policy: WorkflowErrorPolicy| WorkflowDefinition {
        id: id.to_string(),
        name: format!("ErrPolicy-{}", id),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            WorkflowNode {
                id: "n_trig".to_string(),
                kind: "trigger_manual".to_string(),
                label: "Start".to_string(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n_fail".to_string(),
                kind: "drive_incremental".to_string(),
                label: "MissingDrive".to_string(),
                x: 100.0,
                y: 0.0,
                config: json!({ "drive_id": "nonexistent_drive" }),
                on_error: policy,
            },
            WorkflowNode {
                id: "n_down".to_string(),
                kind: "delay".to_string(),
                label: "Downstream".to_string(),
                x: 200.0,
                y: 0.0,
                config: json!({ "seconds": 0 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e1".to_string(),
                source: "n_trig".to_string(),
                source_port: "out".to_string(),
                target: "n_fail".to_string(),
            },
            WorkflowEdge {
                id: "e2".to_string(),
                source: "n_fail".to_string(),
                source_port: "out".to_string(),
                target: "n_down".to_string(),
            },
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };

    let stop_wf = make_error_wf("wf_stop", WorkflowErrorPolicy::Stop);
    let stop_run = execute_workflow(&h.coord, &stop_wf, "Manual", vec![], json!({}))
        .await
        .expect("stop policy workflow should return run record");
    let fail_node = stop_run
        .node_runs
        .iter()
        .find(|r| r.node_id == "n_fail")
        .unwrap();
    let down_node = stop_run
        .node_runs
        .iter()
        .find(|r| r.node_id == "n_down")
        .unwrap();
    assert_eq!(fail_node.status, "failed");
    assert_eq!(
        down_node.status, "skipped",
        "WorkflowErrorPolicy::Stop must mark outgoing edges Inactive and skip downstream node"
    );

    let cont_wf = make_error_wf("wf_cont", WorkflowErrorPolicy::Continue);
    let cont_run = execute_workflow(&h.coord, &cont_wf, "Manual", vec![], json!({}))
        .await
        .expect("continue policy workflow should return run record");
    let cont_down = cont_run
        .node_runs
        .iter()
        .find(|r| r.node_id == "n_down")
        .unwrap();
    assert_eq!(
        cont_down.status, "success",
        "WorkflowErrorPolicy::Continue must still run downstream node"
    );

    // 3. dispatch_internal_event filters by event_type, drive_id, task_id, and enabled state.
    let matching_ev_wf = WorkflowDefinition {
        id: "wf_ev_match".to_string(),
        name: "EventMatch".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![WorkflowNode {
            id: "ev1".to_string(),
            kind: "trigger_event".to_string(),
            label: "OnSync".to_string(),
            x: 0.0,
            y: 0.0,
            config: json!({ "event_type": "sync_completed", "drive_id": "drv_ev" }),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    let other_drive_wf = WorkflowDefinition {
        id: "wf_ev_other".to_string(),
        name: "EventOtherDrive".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![WorkflowNode {
            id: "ev2".to_string(),
            kind: "trigger_event".to_string(),
            label: "OnOtherDrive".to_string(),
            x: 0.0,
            y: 0.0,
            config: json!({ "event_type": "sync_completed", "drive_id": "drv_other" }),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    h.db.upsert_workflow(&matching_ev_wf).await.unwrap();
    h.db.upsert_workflow(&other_drive_wf).await.unwrap();

    dispatch_internal_event(
        h.coord.clone(),
        "sync_completed",
        Some("drv_ev".to_string()),
        None,
        json!({ "ok": true }),
    );
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let runs = h.db.list_workflow_runs("wf_ev_match", 10).await.unwrap();
            if !runs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("matching event workflow should be triggered");
    let other_runs = h.db.list_workflow_runs("wf_ev_other", 10).await.unwrap();
    assert!(
        other_runs.is_empty(),
        "non-matching drive_id workflow must NOT be triggered"
    );

    // 4. tick_cron_workflows fires matching cron once per minute and deduplicates repeat ticks.
    let cron_wf = WorkflowDefinition {
        id: "wf_cron".to_string(),
        name: "EveryMinuteCron".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![WorkflowNode {
            id: "c1".to_string(),
            kind: "trigger_cron".to_string(),
            label: "Cron".to_string(),
            x: 0.0,
            y: 0.0,
            config: json!({ "cron": "* * * * *" }),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    h.db.upsert_workflow(&cron_wf).await.unwrap();

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut scheduled_tasks = tokio::task::JoinSet::new();
    let mut fired_minutes = HashMap::new();
    tick_cron_workflows(
        &h.coord,
        &mut fired_minutes,
        &shutdown_rx,
        &mut scheduled_tasks,
    )
    .await;
    tick_cron_workflows(
        &h.coord,
        &mut fired_minutes,
        &shutdown_rx,
        &mut scheduled_tasks,
    )
    .await;

    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let runs = h.db.list_workflow_runs("wf_cron", 10).await.unwrap();
            if !runs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("cron workflow should fire on first tick");

    // Brief yield to ensure no duplicate second run was spawned.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let cron_runs = h.db.list_workflow_runs("wf_cron", 10).await.unwrap();
    assert_eq!(
        cron_runs.len(),
        1,
        "tick_cron_workflows must deduplicate within the same minute"
    );
}
