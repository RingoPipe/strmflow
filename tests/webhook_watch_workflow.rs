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
use strmflow::engine::{
    renew_drive_watch_channel, renew_expiring_watch_channels, try_renew_drive_watch_channel,
    WatchRenewalOutcome,
};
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
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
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
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };

    let app = build_router(api_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _srv = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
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

async fn spawn_test_api_server(
    h: &TestHarness,
) -> (
    String,
    String,
    tokio::sync::watch::Sender<bool>,
    common::AbortOnDrop,
) {
    let cfg = h.db.load_config().unwrap();
    let api_token = cfg.auth.api_token.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = ApiState {
        coord: h.coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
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
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(api_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    (format!("http://{}", addr), api_token, shutdown_tx, srv)
}

#[tokio::test]
async fn test_stop_drive_watch_during_inflight_renewal_does_not_resurrect_and_stops_orphan() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://strm.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "watch_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_stop_race", "acc1", "tok_watch").await;
    drv.watch_channel_id = "old_ch".to_string();
    drv.watch_resource_id = "old_res".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "orphaned_renew_res",
        "expiration": new_exp_ms.to_string()
    })));
    let (arrived, proceed) = h.mock.add_watch_gate(1);

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;

    let coord_clone = h.coord.clone();
    let renew_task = tokio::spawn(async move {
        renew_drive_watch_channel(
            &coord_clone,
            "drv_stop_race",
            "https://strm.example.com",
            "/gd-webhook",
            "watch_sec",
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("renewal must reach mock /drive/v3/changes/watch");

    // Stop watch while renewal is awaiting Google Drive API.
    let client = reqwest::Client::new();
    let stop_resp = client
        .delete(format!("{}/api/drives/drv_stop_race/watch", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .send()
        .await
        .unwrap();
    assert_eq!(stop_resp.status(), reqwest::StatusCode::OK);

    // Release the in-flight renewal so it attempts CAS commit.
    proceed.notify_one();
    let renewed = tokio::time::timeout(Duration::from_secs(5), renew_task)
        .await
        .expect("renewal task should finish")
        .unwrap();
    assert!(
        !renewed,
        "renewal must return false after stop_drive_watch cleared the channel"
    );

    let final_drive = h.db.get_drive("drv_stop_race").await.unwrap().unwrap();
    assert!(final_drive.watch_channel_id.is_empty());
    assert!(final_drive.watch_resource_id.is_empty());
    assert_eq!(final_drive.watch_expiration, None);

    let reqs = h.mock.recorded_requests();
    let watch_req = reqs
        .iter()
        .find(|r| r.path == "/drive/v3/changes/watch")
        .expect("changes/watch request recorded");
    let orphaned_channel_id = watch_req
        .body
        .as_ref()
        .and_then(|b| b["id"].as_str())
        .expect("watch request id")
        .to_string();

    let stop_bodies: Vec<_> = reqs
        .iter()
        .filter(|r| r.path == "/drive/v3/channels/stop")
        .filter_map(|r| r.body.as_ref())
        .collect();
    assert!(
        stop_bodies
            .iter()
            .any(|b| b["id"] == "old_ch" && b["resourceId"] == "old_res"),
        "stop_drive_watch must stop old_ch; stop calls: {:?}",
        stop_bodies
    );
    assert!(
        stop_bodies
            .iter()
            .any(|b| b["id"] == orphaned_channel_id && b["resourceId"] == "orphaned_renew_res"),
        "renewal must stop orphaned renewed channel on CAS miss; stop calls: {:?}",
        stop_bodies
    );

    srv.abort();
}

#[tokio::test]
async fn test_overlapping_register_and_renewal_commits_one_channel_and_stops_loser() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://strm.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "watch_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_overlap", "acc1", "tok_watch").await;
    drv.total_nodes = 10;
    drv.watch_channel_id = "old_ch".to_string();
    drv.watch_resource_id = "old_res".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    // Renewal is ungated and pops first; register_drive_watch is gated on call 1 and pops second.
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_from_renewal",
        "expiration": new_exp_ms.to_string()
    })));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_from_register",
        "expiration": new_exp_ms.to_string()
    })));
    // Gate the first watch call (register_drive_watch) so renewal wins the CAS race.
    let (arrived, proceed) = h.mock.add_watch_gate(1);

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();
    let reg_url = format!("{}/api/drives/drv_overlap/watch", base_url);
    let reg_token = api_token.clone();
    let register_task = tokio::spawn(async move {
        client
            .post(reg_url)
            .header("authorization", format!("Bearer {}", reg_token))
            .send()
            .await
            .unwrap()
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("register_drive_watch must reach mock /drive/v3/changes/watch");

    // Renewal runs and commits while register_drive_watch is paused in Google HTTPS call.
    let renewed = renew_drive_watch_channel(
        &h.coord,
        "drv_overlap",
        "https://strm.example.com",
        "/gd-webhook",
        "watch_sec",
    )
    .await;
    assert!(renewed, "renewal should win the CAS race");

    // Release register_drive_watch; it must hit CAS conflict (409) and stop its losing channel.
    proceed.notify_one();
    let reg_resp = tokio::time::timeout(Duration::from_secs(5), register_task)
        .await
        .expect("register task should finish")
        .unwrap();
    assert_eq!(reg_resp.status(), reqwest::StatusCode::CONFLICT);

    let persisted = h.db.get_drive("drv_overlap").await.unwrap().unwrap();
    assert_eq!(persisted.watch_resource_id, "res_from_renewal");

    let reqs = h.mock.recorded_requests();
    let watch_reqs: Vec<_> = reqs
        .iter()
        .filter(|r| r.path == "/drive/v3/changes/watch")
        .collect();
    assert_eq!(watch_reqs.len(), 2);
    let losing_channel_id = watch_reqs[0]
        .body
        .as_ref()
        .and_then(|b| b["id"].as_str())
        .expect("first watch request channel id")
        .to_string();

    let stop_bodies: Vec<_> = reqs
        .iter()
        .filter(|r| r.path == "/drive/v3/channels/stop")
        .filter_map(|r| r.body.as_ref())
        .collect();
    assert!(
        stop_bodies
            .iter()
            .any(|b| b["id"] == losing_channel_id && b["resourceId"] == "res_from_register"),
        "losing register_drive_watch must stop its newly registered channel; stop calls: {:?}",
        stop_bodies
    );
    assert!(
        stop_bodies
            .iter()
            .any(|b| b["id"] == "old_ch" && b["resourceId"] == "old_res"),
        "winning renewal must stop old_ch; stop calls: {:?}",
        stop_bodies
    );

    srv.abort();
}

#[tokio::test]
async fn test_update_drive_watch_account_clears_watch_atomically_stops_old_after_commit_and_preserves_sync(
) {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    h.seed_account("acc2").await;

    let full_ts = chrono::DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let inc_ts = chrono::DateTime::parse_from_rfc3339("2026-06-01T10:20:00Z")
        .unwrap()
        .with_timezone(&Utc);

    let mut drv = h.seed_drive("drv_switch", "acc1", "tok_sync_999").await;
    drv.total_nodes = 555;
    drv.last_full_sync_at = Some(full_ts);
    drv.last_inc_sync_at = Some(inc_ts);
    drv.watch_channel_id = "ch_old_acct".to_string();
    drv.watch_resource_id = "res_old_acct".to_string();
    drv.watch_expiration = Some((Utc::now().timestamp() + 86400) * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    // Assert inside POST /drive/v3/channels/stop that watch columns were already cleared
    // and watch_account_id was already committed before the HTTPS stop call.
    let db_check = h.db.clone();
    let cleared_before_stop = Arc::new(AtomicBool::new(false));
    let cleared_flag = cleared_before_stop.clone();
    h.mock.set_on_stop_hook(move || {
        let db_check = db_check.clone();
        let cleared_flag = cleared_flag.clone();
        async move {
            if let Ok(Some(d)) = db_check.get_drive("drv_switch").await {
                if d.watch_account_id == "acc2"
                    && d.watch_channel_id.is_empty()
                    && d.watch_resource_id.is_empty()
                    && d.watch_expiration.is_none()
                    && d.start_page_token == "tok_sync_999"
                {
                    cleared_flag.store(true, Ordering::SeqCst);
                }
            }
        }
    });

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();
    let resp = client
        .put(format!("{}/api/drives/drv_switch", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&json!({
            "watch_account_id": "acc2",
            "remark": "switched watch account"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body["notice"].is_string());
    assert_eq!(body["drive"]["watch_account_id"], json!("acc2"));
    assert_eq!(body["drive"]["watch_channel_id"], json!(""));
    assert_eq!(body["drive"]["start_page_token"], json!("tok_sync_999"));
    assert_eq!(body["drive"]["total_nodes"], json!(555));

    assert!(
        cleared_before_stop.load(Ordering::SeqCst),
        "watch columns must be cleared and committed before stop_watch_channel HTTPS call"
    );

    let persisted = h.db.get_drive("drv_switch").await.unwrap().unwrap();
    assert_eq!(persisted.watch_account_id, "acc2");
    assert!(persisted.watch_channel_id.is_empty());
    assert!(persisted.watch_resource_id.is_empty());
    assert_eq!(persisted.watch_expiration, None);
    assert_eq!(persisted.start_page_token, "tok_sync_999");
    assert_eq!(persisted.total_nodes, 555);
    assert_eq!(persisted.last_full_sync_at, Some(full_ts));
    assert_eq!(persisted.last_inc_sync_at, Some(inc_ts));

    let stop_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/drive/v3/channels/stop")
        .collect();
    assert_eq!(stop_reqs.len(), 1);
    let stop_body = stop_reqs[0].body.as_ref().unwrap();
    assert_eq!(stop_body["id"], "ch_old_acct");
    assert_eq!(stop_body["resourceId"], "res_old_acct");

    srv.abort();
}

async fn configure_watch_server_settings(h: &TestHarness) {
    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://strm.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "watch_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();
}

#[tokio::test]
async fn test_watch_renewal_backs_off_on_http_500_and_honors_429_retry_after() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv_500 = h.seed_drive("drv_backoff_500", "acc1", "tok_500").await;
    drv_500.watch_channel_id = "ch_500".to_string();
    drv_500.watch_resource_id = "res_500".to_string();
    drv_500.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_500).await.unwrap();

    h.mock.push_watch(MockResponse::err(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "error": { "code": 500, "message": "temporary outage" } }),
    ));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "repeated ticks after HTTP 500 must back off and issue only one watch request"
    );

    // Clear the 500 drive so the Retry-After scenario isolates its own request count.
    h.db.delete_drive("drv_backoff_500").await.unwrap();
    h.mock.clear_requests();

    let mut drv_429 = h.seed_drive("drv_backoff_429", "acc1", "tok_429").await;
    drv_429.watch_channel_id = "ch_429".to_string();
    drv_429.watch_resource_id = "res_429".to_string();
    drv_429.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_429).await.unwrap();

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    h.mock.push_watch(
        MockResponse::err(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": { "code": 429, "message": "rate limited" } }),
        )
        .with_header("retry-after", "1"),
    );
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_429_recovered",
        "expiration": new_exp_ms.to_string()
    })));

    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "immediate tick during Retry-After window must not issue another watch request"
    );

    tokio::time::sleep(Duration::from_millis(1150)).await;
    assert_eq!(
        renew_expiring_watch_channels(&h.coord).await,
        1,
        "renewal must resume and succeed once Retry-After window expires"
    );
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 2);
    let updated = h.db.get_drive("drv_backoff_429").await.unwrap().unwrap();
    assert_eq!(updated.watch_resource_id, "res_429_recovered");
}

#[tokio::test]
async fn test_watch_renewal_suppresses_terminal_faults_until_fingerprint_changes() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    h.seed_account("acc2").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;

    // Missing watch account is suppressed until watch_account_id changes.
    let mut drv_missing_acc = h.seed_drive("drv_missing_acc", "acc1", "tok_ma").await;
    drv_missing_acc.watch_account_id = "acc_nonexistent".to_string();
    drv_missing_acc.watch_channel_id = "ch_ma".to_string();
    drv_missing_acc.watch_resource_id = "res_ma".to_string();
    drv_missing_acc.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_missing_acc).await.unwrap();

    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    let err_logs_after_first = h
        .coord
        .log_ring
        .lock()
        .iter()
        .filter(|e| e.scope == "WatchRenew" && e.level == "ERROR")
        .count();
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    let err_logs_after_second = h
        .coord
        .log_ring
        .lock()
        .iter()
        .filter(|e| e.scope == "WatchRenew" && e.level == "ERROR")
        .count();
    assert_eq!(
        err_logs_after_first, err_logs_after_second,
        "suppressed missing-account drive must not spam error logs on subsequent ticks"
    );
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 0);

    drv_missing_acc.watch_account_id = "acc2".to_string();
    h.db.upsert_drive(&drv_missing_acc).await.unwrap();
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_ma_ok",
        "expiration": new_exp_ms.to_string()
    })));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 1);
    assert_eq!(
        h.db.get_drive("drv_missing_acc")
            .await
            .unwrap()
            .unwrap()
            .watch_resource_id,
        "res_ma_ok"
    );

    // Empty or whitespace-only start_page_token is rejected locally and suppressed until updated.
    h.mock.clear_requests();
    let mut drv_empty_tok = h.seed_drive("drv_empty_tok", "acc1", "   ").await;
    drv_empty_tok.watch_channel_id = "ch_et".to_string();
    drv_empty_tok.watch_resource_id = "res_et".to_string();
    drv_empty_tok.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_empty_tok).await.unwrap();

    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        0,
        "empty start_page_token must never call register_watch_channel"
    );

    drv_empty_tok.start_page_token = "tok_populated".to_string();
    h.db.upsert_drive(&drv_empty_tok).await.unwrap();
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_et_ok",
        "expiration": new_exp_ms.to_string()
    })));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 1);
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 1);

    // HTTP 400, 403, and 404 responses suppress retries until start_page_token or watch_account_id changes.
    for (idx, status) in [
        axum::http::StatusCode::BAD_REQUEST,
        axum::http::StatusCode::FORBIDDEN,
        axum::http::StatusCode::NOT_FOUND,
    ]
    .into_iter()
    .enumerate()
    {
        h.mock.clear_requests();
        let drive_id = format!("drv_terminal_{}", status.as_u16());
        let mut drv = h.seed_drive(&drive_id, "acc1", "tok_initial").await;
        drv.watch_channel_id = format!("ch_{}", idx);
        drv.watch_resource_id = format!("res_{}", idx);
        drv.watch_expiration = Some(now_ms + 3600 * 1000);
        h.db.upsert_drive(&drv).await.unwrap();

        h.mock.push_watch(MockResponse::err(
            status,
            json!({ "error": { "code": status.as_u16(), "message": "terminal fault" } }),
        ));
        assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
        assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
        assert_eq!(
            h.mock.count_requests("/drive/v3/changes/watch"),
            1,
            "HTTP {} must suppress subsequent watch renewal calls",
            status.as_u16()
        );

        if idx % 2 == 0 {
            drv.start_page_token = "tok_updated".to_string();
        } else {
            drv.watch_account_id = "acc2".to_string();
        }
        h.db.upsert_drive(&drv).await.unwrap();
        h.mock.push_watch(MockResponse::ok(json!({
            "resourceId": format!("res_recovered_{}", status.as_u16()),
            "expiration": new_exp_ms.to_string()
        })));
        assert_eq!(renew_expiring_watch_channels(&h.coord).await, 1);
        assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 2);
    }
}

#[tokio::test]
async fn test_watch_renewal_rejects_missing_or_blank_resource_id_without_mutating_state() {
    let h = TestHarness::new().await;
    let acc = h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let future_exp_ms = now_ms + 6 * 24 * 3600 * 1000;

    // Direct register_watch_channel check for omitted resourceId.
    h.mock.push_watch(MockResponse::ok(json!({
        "expiration": future_exp_ms.to_string()
    })));
    let omitted_err = h
        .gdrive
        .drive()
        .register_watch_channel(
            &acc,
            "drv_blank_res",
            true,
            "tok_1",
            "https://strm.example.com/gd-webhook",
            "watch_sec",
        )
        .await
        .expect_err("omitted resourceId on HTTP 200 must fail");
    assert!(omitted_err.to_string().contains("resourceId"));

    // Renewal pass with whitespace-only resourceId must preserve SQLite watch fields and never stop old channel.
    h.mock.clear_requests();
    let old_exp_ms = now_ms + 3600 * 1000;
    let mut drv = h.seed_drive("drv_blank_res", "acc1", "tok_1").await;
    drv.watch_channel_id = "keep_ch_blank".to_string();
    drv.watch_resource_id = "keep_res_blank".to_string();
    drv.watch_expiration = Some(old_exp_ms);
    h.db.upsert_drive(&drv).await.unwrap();

    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "   ",
        "expiration": future_exp_ms.to_string()
    })));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/channels/stop"),
        0,
        "invalid empty resourceId response must never call stop_watch_channel"
    );

    let kept = h.db.get_drive("drv_blank_res").await.unwrap().unwrap();
    assert_eq!(kept.watch_channel_id, "keep_ch_blank");
    assert_eq!(kept.watch_resource_id, "keep_res_blank");
    assert_eq!(kept.watch_expiration, Some(old_exp_ms));
}

#[tokio::test]
async fn test_watch_renewal_cancels_promptly_on_shutdown_without_recording_failure() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_shutdown", "acc1", "tok_sd").await;
    drv.watch_channel_id = "ch_sd".to_string();
    drv.watch_resource_id = "res_sd".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let (arrived, proceed) = h.mock.add_watch_gate(1);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = h.coord.clone().with_shutdown_rx(shutdown_rx);

    let coord_task = coord.clone();
    let renew_task = tokio::spawn(async move {
        try_renew_drive_watch_channel(
            &coord_task,
            "drv_shutdown",
            "https://strm.example.com",
            "/gd-webhook",
            "watch_sec",
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("renewal should reach blocked /drive/v3/changes/watch");

    let _ = shutdown_tx.send(true);
    let outcome = tokio::time::timeout(Duration::from_secs(2), renew_task)
        .await
        .expect("shutdown must cancel in-flight watch renewal promptly")
        .unwrap()
        .expect("shutdown cancellation must return Ok(Skipped), not Err");
    assert_eq!(outcome, WatchRenewalOutcome::Skipped);

    let err_logs = coord
        .log_ring
        .lock()
        .iter()
        .filter(|e| e.scope == "WatchRenew" && e.level == "ERROR")
        .count();
    assert_eq!(
        err_logs, 0,
        "shutdown cancellation must not emit spurious WatchRenew error logs"
    );

    // Release the mock gate so the background axum handler finishes cleanly.
    proceed.notify_one();
}

#[tokio::test]
async fn test_watch_renewal_treats_403_rate_limit_and_401_as_transient_with_token_refresh() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;

    // HTTP 403 rateLimitExceeded with Retry-After must be treated as transient and recover.
    let mut drv_403 = h.seed_drive("drv_403_rl", "acc1", "tok_403").await;
    drv_403.watch_channel_id = "ch_403".to_string();
    drv_403.watch_resource_id = "res_403".to_string();
    drv_403.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_403).await.unwrap();

    h.mock.push_watch(
        MockResponse::err(
            axum::http::StatusCode::FORBIDDEN,
            json!({
                "error": {
                    "code": 403,
                    "message": "User Rate Limit Exceeded",
                    "errors": [{ "reason": "userRateLimitExceeded" }]
                }
            }),
        )
        .with_header("retry-after", "1"),
    );
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_403_recovered",
        "expiration": new_exp_ms.to_string()
    })));

    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "immediate tick during 403 rate-limit Retry-After window must back off"
    );

    tokio::time::sleep(Duration::from_millis(1150)).await;
    assert_eq!(
        renew_expiring_watch_channels(&h.coord).await,
        1,
        "403 rateLimitExceeded must resume after Retry-After expires instead of suppressing"
    );
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 2);
    let updated_403 = h.db.get_drive("drv_403_rl").await.unwrap().unwrap();
    assert_eq!(updated_403.watch_resource_id, "res_403_recovered");

    // HTTP 401 must trigger a single force-refresh via /token and succeed on the retry.
    h.mock.clear_requests();
    let mut drv_401 = h.seed_drive("drv_401_refresh", "acc1", "tok_401").await;
    drv_401.watch_channel_id = "ch_401".to_string();
    drv_401.watch_resource_id = "res_401".to_string();
    drv_401.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv_401).await.unwrap();

    h.mock.push_watch(MockResponse::err(
        axum::http::StatusCode::UNAUTHORIZED,
        json!({ "error": { "code": 401, "message": "Invalid Credentials" } }),
    ));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_401_refreshed",
        "expiration": new_exp_ms.to_string()
    })));

    assert_eq!(
        renew_expiring_watch_channels(&h.coord).await,
        1,
        "initial 401 should force-refresh access token and succeed on immediate retry"
    );
    assert_eq!(h.mock.count_requests("/token"), 1);
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 2);
    let updated_401 = h.db.get_drive("drv_401_refresh").await.unwrap().unwrap();
    assert_eq!(updated_401.watch_resource_id, "res_401_refreshed");
}

#[tokio::test]
async fn test_watch_renewal_clears_suppression_when_callback_settings_change() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;

    let mut drv = h.seed_drive("drv_cb_cfg", "acc1", "tok_cb").await;
    drv.watch_channel_id = "ch_cb".to_string();
    drv.watch_resource_id = "res_cb".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    h.mock.push_watch(MockResponse::err(
        axum::http::StatusCode::BAD_REQUEST,
        json!({ "error": { "code": 400, "message": "invalid webhook address" } }),
    ));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "HTTP 400 must suppress retries while callback config is unchanged"
    );

    // Operator fixes public_url in Global Settings -> suppression clears immediately.
    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://fixed.example.com".to_string();
    h.db.save_config(&cfg).await.unwrap();

    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_cb_fixed",
        "expiration": new_exp_ms.to_string()
    })));
    assert_eq!(
        renew_expiring_watch_channels(&h.coord).await,
        1,
        "updating public_url must invalidate suppression fingerprint and allow immediate renewal"
    );
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 2);
    let updated = h.db.get_drive("drv_cb_cfg").await.unwrap().unwrap();
    assert_eq!(updated.watch_resource_id, "res_cb_fixed");
}

#[tokio::test]
async fn test_api_watch_stop_and_drive_delete_clear_watch_renewal_throttle() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;
    configure_watch_server_settings(&h).await;

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_api_clear", "acc1", "tok_api").await;
    drv.watch_channel_id = "ch_api".to_string();
    drv.watch_resource_id = "res_api".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    h.mock.push_watch(MockResponse::err(
        axum::http::StatusCode::BAD_REQUEST,
        json!({ "error": { "code": 400, "message": "bad webhook" } }),
    ));
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(renew_expiring_watch_channels(&h.coord).await, 0);
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 1);

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();
    let stop_resp = client
        .delete(format!("{}/api/drives/drv_api_clear/watch", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .send()
        .await
        .unwrap();
    assert_eq!(stop_resp.status(), reqwest::StatusCode::OK);

    // Re-seeding the exact same watch fields after API stop must not be suppressed.
    h.db.upsert_drive(&drv).await.unwrap();
    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_after_api_stop",
        "expiration": new_exp_ms.to_string()
    })));
    assert_eq!(
        renew_expiring_watch_channels(&h.coord).await,
        1,
        "manual watch stop must clear cached suppression entry"
    );

    let del_resp = client
        .delete(format!("{}/api/drives/drv_api_clear", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), reqwest::StatusCode::OK);

    srv.abort();
}

async fn spawn_test_api_server_with_grace(
    h: &TestHarness,
) -> (
    String,
    String,
    Arc<Mutex<strmflow::api::WebhookGraceState>>,
    tokio::sync::watch::Sender<bool>,
    common::AbortOnDrop,
) {
    let cfg = h.db.load_config().unwrap();
    let api_token = cfg.auth.api_token.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let webhook_grace = Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default()));
    let api_state = ApiState {
        coord: h.coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::clone(&webhook_grace),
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
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(api_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    (
        format!("http://{}", addr),
        api_token,
        webhook_grace,
        shutdown_tx,
        srv,
    )
}

#[tokio::test]
async fn test_put_config_webhook_change_auto_reregisters_active_watches_with_grace_window_and_expiry(
) {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://old.example.com".to_string();
    cfg.server.gd_webhook_path = "/hooks/gd-v1".to_string();
    cfg.server.gd_webhook_secret = "old_secret_123".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let far_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    let mut active_drv = h.seed_drive("drv_reconcile_active", "acc1", "tok_1").await;
    active_drv.watch_channel_id = "old_ch_reconcile".to_string();
    active_drv.watch_resource_id = "old_res_reconcile".to_string();
    active_drv.watch_expiration = Some(far_exp_ms);
    h.db.upsert_drive(&active_drv).await.unwrap();

    let _inactive_drv = h
        .seed_drive("drv_reconcile_inactive", "acc1", "tok_2")
        .await;

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000 + 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "new_res_reconcile",
        "expiration": new_exp_ms.to_string()
    })));

    let db_check = h.db.clone();
    let persisted_before_stop = Arc::new(AtomicBool::new(false));
    let persisted_flag = Arc::clone(&persisted_before_stop);
    h.mock.set_on_stop_hook(move || {
        let db_check = db_check.clone();
        let persisted_flag = persisted_flag.clone();
        async move {
            if let Ok(Some(d)) = db_check.get_drive("drv_reconcile_active").await {
                if d.watch_channel_id != "old_ch_reconcile"
                    && d.watch_resource_id == "new_res_reconcile"
                {
                    persisted_flag.store(true, Ordering::SeqCst);
                }
            }
        }
    });

    let (base_url, api_token, webhook_grace, _shutdown_tx, srv) =
        spawn_test_api_server_with_grace(&h).await;
    let client = reqwest::Client::new();

    let mut updated_cfg = cfg.clone();
    updated_cfg.server.public_url = "https://new.example.com".to_string();
    updated_cfg.server.gd_webhook_path = "/hooks/gd-v2".to_string();
    updated_cfg.server.gd_webhook_secret = "new_secret_456".to_string();

    let put_resp = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&updated_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(put_resp.status(), reqwest::StatusCode::OK);

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if h.mock.count_requests("/drive/v3/channels/stop") >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("background reconciliation should register replacement watch and stop old channel");

    assert!(
        persisted_before_stop.load(Ordering::SeqCst),
        "new watch channel must be persisted via CAS before stopping the replaced channel"
    );
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "only the active watched drive should be re-registered"
    );

    let watch_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/drive/v3/changes/watch")
        .collect();
    let watch_body = watch_reqs[0].body.as_ref().expect("watch JSON body");
    assert_eq!(watch_body["address"], "https://new.example.com/hooks/gd-v2");
    assert_eq!(watch_body["token"], "new_secret_456");

    let refreshed =
        h.db.get_drive("drv_reconcile_active")
            .await
            .unwrap()
            .unwrap();
    assert_ne!(refreshed.watch_channel_id, "old_ch_reconcile");
    assert_eq!(refreshed.watch_resource_id, "new_res_reconcile");

    let grace_old_path_and_secret = client
        .post(format!("{}/hooks/gd-v1", base_url))
        .header("x-goog-channel-id", &refreshed.watch_channel_id)
        .header("x-goog-channel-token", "old_secret_123")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(
        grace_old_path_and_secret.status(),
        reqwest::StatusCode::OK,
        "previous webhook path and secret must succeed during grace window"
    );

    let new_path_new_secret = client
        .post(format!("{}/hooks/gd-v2", base_url))
        .header("x-goog-channel-id", &refreshed.watch_channel_id)
        .header("x-goog-channel-token", "new_secret_456")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(new_path_new_secret.status(), reqwest::StatusCode::OK);

    webhook_grace.lock().prune_expired_at(
        std::time::Instant::now()
            + strmflow::api::WEBHOOK_CONFIG_GRACE_WINDOW
            + Duration::from_secs(1),
    );

    let expired_path_resp = client
        .post(format!("{}/hooks/gd-v1", base_url))
        .header("x-goog-channel-id", &refreshed.watch_channel_id)
        .header("x-goog-channel-token", "new_secret_456")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(
        expired_path_resp.status(),
        reqwest::StatusCode::NOT_FOUND,
        "previous custom webhook path must be rejected after grace expiry"
    );

    let expired_secret_resp = client
        .post(format!("{}/hooks/gd-v2", base_url))
        .header("x-goog-channel-id", &refreshed.watch_channel_id)
        .header("x-goog-channel-token", "old_secret_123")
        .header("x-goog-resource-state", "sync")
        .send()
        .await
        .unwrap();
    assert_eq!(
        expired_secret_resp.status(),
        reqwest::StatusCode::FORBIDDEN,
        "previous webhook secret must be rejected with 403 after grace expiry"
    );

    srv.abort();
}

#[tokio::test]
async fn test_put_config_clearing_or_non_https_public_url_stops_active_watches() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://strm.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "watch_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_stop_on_clear", "acc1", "tok_clear").await;
    drv.watch_channel_id = "ch_clear_1".to_string();
    drv.watch_resource_id = "res_clear_1".to_string();
    drv.watch_expiration = Some(now_ms + 5 * 24 * 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();

    // Unrelated config save must not touch watch channels.
    let mut unrelated = cfg.clone();
    unrelated.server.debounce_seconds = 12;
    let resp_unrelated = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&unrelated)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_unrelated.status(), reqwest::StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 0);
    assert_eq!(h.mock.count_requests("/drive/v3/channels/stop"), 0);

    // Clearing public_url stops the active watch channel and clears stored metadata.
    let mut cleared_cfg = unrelated.clone();
    cleared_cfg.server.public_url.clear();
    let resp_clear = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&cleared_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_clear.status(), reqwest::StatusCode::OK);

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = h.db.get_drive("drv_stop_on_clear").await.unwrap().unwrap();
            if d.watch_channel_id.is_empty()
                && h.mock.count_requests("/drive/v3/channels/stop") >= 1
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("clearing public_url must stop active watch and clear metadata");

    let cleared_drive = h.db.get_drive("drv_stop_on_clear").await.unwrap().unwrap();
    assert!(cleared_drive.watch_channel_id.is_empty());
    assert!(cleared_drive.watch_resource_id.is_empty());
    assert!(cleared_drive.watch_expiration.is_none());

    // Switching public_url to plain HTTP also stops active watches and clears metadata.
    drv.watch_channel_id = "ch_clear_2".to_string();
    drv.watch_resource_id = "res_clear_2".to_string();
    h.db.upsert_drive(&drv).await.unwrap();

    let mut http_cfg = cleared_cfg.clone();
    http_cfg.server.public_url = "http://insecure.example.com".to_string();
    let resp_http = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&http_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_http.status(), reqwest::StatusCode::OK);

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = h.db.get_drive("drv_stop_on_clear").await.unwrap().unwrap();
            if d.watch_channel_id.is_empty()
                && h.mock.count_requests("/drive/v3/channels/stop") >= 2
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("non-HTTPS public_url must stop active watch and clear metadata");

    let http_drive = h.db.get_drive("drv_stop_on_clear").await.unwrap().unwrap();
    assert!(http_drive.watch_channel_id.is_empty());
    assert!(http_drive.watch_resource_id.is_empty());
    assert!(http_drive.watch_expiration.is_none());
    assert_eq!(h.mock.count_requests("/drive/v3/changes/watch"), 0);

    srv.abort();
}

#[tokio::test]
async fn test_put_config_rapid_url1_to_url2_coalesces_without_cas_inversion() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://initial.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "rapid_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let far_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    let mut drv = h.seed_drive("drv_rapid_urls", "acc1", "tok_rapid").await;
    drv.watch_channel_id = "ch_initial".to_string();
    drv.watch_resource_id = "res_initial".to_string();
    drv.watch_expiration = Some(far_exp_ms);
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = far_exp_ms + 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_url1",
        "expiration": new_exp_ms.to_string()
    })));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_url2",
        "expiration": new_exp_ms.to_string()
    })));
    // Gate the first watch call (url1) so url2 arrives while pass 1 is in flight.
    let (arrived, proceed) = h.mock.add_watch_gate(1);

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();

    let mut cfg_url1 = cfg.clone();
    cfg_url1.server.public_url = "https://url1.example.com".to_string();
    let resp1 = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&cfg_url1)
        .send()
        .await
        .unwrap();
    assert_eq!(resp1.status(), reqwest::StatusCode::OK);

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("pass 1 reconciliation must reach /drive/v3/changes/watch");

    // Save url2 while pass 1 is blocked; single-flight coalescing must queue a follow-up pass.
    let mut cfg_url2 = cfg_url1.clone();
    cfg_url2.server.public_url = "https://url2.example.com".to_string();
    let resp2 = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&cfg_url2)
        .send()
        .await
        .unwrap();
    assert_eq!(resp2.status(), reqwest::StatusCode::OK);

    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        h.mock.count_requests("/drive/v3/changes/watch"),
        1,
        "rapid second save must not overlap a concurrent reconciliation watch call"
    );

    // Release pass 1; pass 2 must run sequentially and commit url2 cleanly.
    proceed.notify_one();

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = h.db.get_drive("drv_rapid_urls").await.unwrap().unwrap();
            if d.watch_resource_id == "res_url2"
                && h.mock.count_requests("/drive/v3/channels/stop") >= 2
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("coalesced follow-up pass must commit url2 and stop prior channels");

    let watch_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/drive/v3/changes/watch")
        .collect();
    assert_eq!(watch_reqs.len(), 2);
    assert_eq!(
        watch_reqs[0].body.as_ref().unwrap()["address"],
        "https://url1.example.com/gd-webhook"
    );
    assert_eq!(
        watch_reqs[1].body.as_ref().unwrap()["address"],
        "https://url2.example.com/gd-webhook"
    );

    let final_drive = h.db.get_drive("drv_rapid_urls").await.unwrap().unwrap();
    assert_eq!(final_drive.watch_resource_id, "res_url2");

    srv.abort();
}

#[tokio::test]
async fn test_put_config_rapid_clear_to_https_preserves_restored_watch_channel() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://initial.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "clear_https_sec".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let far_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    let mut drv = h.seed_drive("drv_clear_https", "acc1", "tok_ch").await;
    drv.total_nodes = 10;
    drv.watch_channel_id = "ch_before_clear".to_string();
    drv.watch_resource_id = "res_before_clear".to_string();
    drv.watch_expiration = Some(far_exp_ms);
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = far_exp_ms + 3600 * 1000;
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_after_restore",
        "expiration": new_exp_ms.to_string()
    })));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_after_restore_rereg",
        "expiration": new_exp_ms.to_string()
    })));

    // Pause stop_watch_channel on the clear pass so the restore save + manual register
    // arrive before the clear pass finishes; live HTTPS re-check and coalescing must keep
    // the restored watch active.
    let stop_arrived = Arc::new(tokio::sync::Notify::new());
    let stop_proceed = Arc::new(tokio::sync::Notify::new());
    let arrived_hook = Arc::clone(&stop_arrived);
    let proceed_hook = Arc::clone(&stop_proceed);
    let stop_gated_once = Arc::new(AtomicBool::new(false));
    let gated_flag = Arc::clone(&stop_gated_once);
    h.mock.set_on_stop_hook(move || {
        let arrived_hook = Arc::clone(&arrived_hook);
        let proceed_hook = Arc::clone(&proceed_hook);
        let gated_flag = Arc::clone(&gated_flag);
        async move {
            if !gated_flag.swap(true, Ordering::SeqCst) {
                arrived_hook.notify_one();
                proceed_hook.notified().await;
            }
        }
    });

    let (base_url, api_token, _shutdown_tx, srv) = spawn_test_api_server(&h).await;
    let client = reqwest::Client::new();

    let mut cleared_cfg = cfg.clone();
    cleared_cfg.server.public_url.clear();
    let resp_clear = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&cleared_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_clear.status(), reqwest::StatusCode::OK);

    // Wait for the clear pass to hit stop (or restore immediately if it has not cleared yet).
    let hit_stop = tokio::time::timeout(Duration::from_secs(2), stop_arrived.notified())
        .await
        .is_ok();

    let mut restored_cfg = cleared_cfg.clone();
    restored_cfg.server.public_url = "https://restored.example.com".to_string();
    let resp_restore = client
        .put(format!("{}/api/config", base_url))
        .header("authorization", format!("Bearer {}", api_token))
        .json(&restored_cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_restore.status(), reqwest::StatusCode::OK);

    if hit_stop {
        // Re-register watch via API while clear pass is finishing its old-channel stop call.
        let reg_resp = client
            .post(format!("{}/api/drives/drv_clear_https/watch", base_url))
            .header("authorization", format!("Bearer {}", api_token))
            .send()
            .await
            .unwrap();
        assert_eq!(reg_resp.status(), reqwest::StatusCode::OK);
        stop_proceed.notify_one();
    }

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = h.db.get_drive("drv_clear_https").await.unwrap().unwrap();
            if !d.watch_channel_id.is_empty()
                && d.watch_channel_id != "ch_before_clear"
                && h.mock.count_requests("/drive/v3/changes/watch") >= 1
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("restored HTTPS config must keep an active watch channel");

    // Allow any coalesced follow-up pass to finish and verify the channel remains active.
    tokio::time::sleep(Duration::from_millis(120)).await;
    let final_drive = h.db.get_drive("drv_clear_https").await.unwrap().unwrap();
    assert!(
        !final_drive.watch_channel_id.is_empty(),
        "stale clear pass must never wipe a restored HTTPS watch channel"
    );
    let last_watch = h
        .mock
        .recorded_requests()
        .into_iter()
        .rfind(|r| r.path == "/drive/v3/changes/watch")
        .expect("at least one watch registration");
    assert_eq!(
        last_watch.body.as_ref().unwrap()["address"],
        "https://restored.example.com/gd-webhook"
    );

    srv.abort();
}

#[tokio::test]
async fn test_force_active_reconcile_retries_once_after_racing_scheduled_renewal_cas() {
    let h = TestHarness::new().await;
    h.seed_account("acc1").await;

    let mut cfg = h.db.load_config().unwrap();
    cfg.server.public_url = "https://new-reconcile.example.com".to_string();
    cfg.server.gd_webhook_path = "/gd-webhook".to_string();
    cfg.server.gd_webhook_secret = "new_secret".to_string();
    h.db.save_config(&cfg).await.unwrap();

    let now_ms = Utc::now().timestamp() * 1000;
    let mut drv = h.seed_drive("drv_cas_retry", "acc1", "tok_cas").await;
    drv.watch_channel_id = "ch_old".to_string();
    drv.watch_resource_id = "res_old".to_string();
    drv.watch_expiration = Some(now_ms + 3600 * 1000);
    h.db.upsert_drive(&drv).await.unwrap();

    let new_exp_ms = now_ms + 6 * 24 * 3600 * 1000;
    // Scheduled renewal is ungated and pops first; gated reconcile attempt 1 pops second;
    // reconcile retry attempt 2 pops third.
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_from_scheduled",
        "expiration": new_exp_ms.to_string()
    })));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_reconcile_attempt1",
        "expiration": new_exp_ms.to_string()
    })));
    h.mock.push_watch(MockResponse::ok(json!({
        "resourceId": "res_reconcile_attempt2",
        "expiration": new_exp_ms.to_string()
    })));
    let (arrived, proceed) = h.mock.add_watch_gate(1);

    let coord_reconcile = h.coord.clone();
    let reconcile_task = tokio::spawn(async move {
        strmflow::engine::reconcile_active_watch_channels(&coord_reconcile).await
    });

    tokio::time::timeout(Duration::from_secs(5), arrived.notified())
        .await
        .expect("reconcile attempt 1 must reach /drive/v3/changes/watch");

    // Simulate a racing scheduled renewal committing with the old webhook config.
    let renewed = renew_drive_watch_channel(
        &h.coord,
        "drv_cas_retry",
        "https://old-scheduled.example.com",
        "/gd-webhook",
        "old_secret",
    )
    .await;
    assert!(renewed, "racing scheduled renewal should commit first");

    // Release reconcile attempt 1; it must stop its orphaned channel, retry once, and commit.
    proceed.notify_one();
    let report = tokio::time::timeout(Duration::from_secs(5), reconcile_task)
        .await
        .expect("reconcile task should finish")
        .unwrap();
    assert_eq!(report.reregistered, 1);
    assert_eq!(report.failed, 0);

    let final_drive = h.db.get_drive("drv_cas_retry").await.unwrap().unwrap();
    assert_eq!(final_drive.watch_resource_id, "res_reconcile_attempt2");

    let watch_reqs: Vec<_> = h
        .mock
        .recorded_requests()
        .into_iter()
        .filter(|r| r.path == "/drive/v3/changes/watch")
        .collect();
    assert_eq!(watch_reqs.len(), 3);
    assert_eq!(
        watch_reqs[2].body.as_ref().unwrap()["address"],
        "https://new-reconcile.example.com/gd-webhook"
    );
    assert_eq!(watch_reqs[2].body.as_ref().unwrap()["token"], "new_secret");
}
