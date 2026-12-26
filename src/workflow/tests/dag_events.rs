use super::super::{dispatch_internal_event, execute_workflow};
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::WorkflowDefinition;
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn test_dag_conditional_branching_and_parallel_merge() {
    let tmp_dir =
        std::env::temp_dir().join(format!("strmflow_wf_test_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let wf = WorkflowDefinition {
        id: "wf_dag_1".into(),
        name: "Conditional + Parallel".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "secret".into(),
        nodes: vec![
            mk_node("trig", "trigger_webhook", "Webhook", json!({})),
            mk_node(
                "cond",
                "condition",
                "Check Anime",
                json!({"rule": "payload_contains", "keyword": "anime"}),
            ),
            mk_node("pa", "delay", "Parallel A", json!({"seconds": 0})),
            mk_node("pb", "delay", "Parallel B", json!({"seconds": 0})),
            mk_node("pf", "delay", "False Path", json!({"seconds": 0})),
            mk_node("mrg", "merge", "Merge", json!({})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "cond"),
            mk_edge("e2", "cond", "true", "pa"),
            mk_edge("e3", "cond", "true", "pb"),
            mk_edge("e4", "cond", "false", "pf"),
            mk_edge("e5", "pa", "out", "mrg"),
            mk_edge("e6", "pb", "out", "mrg"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(
        &coord,
        &wf,
        "WebhookTest",
        vec!["trig".into()],
        json!({"library": "new anime"}),
    )
    .await
    .unwrap();

    assert_eq!(rec.status, "success");
    let st_of = |id: &str| {
        rec.node_runs
            .iter()
            .find(|r| r.node_id == id)
            .map(|r| r.status.as_str())
            .unwrap()
    };
    assert_eq!(st_of("trig"), "success");
    assert_eq!(st_of("cond"), "success");
    assert_eq!(st_of("pa"), "success");
    assert_eq!(st_of("pb"), "success");
    assert_eq!(st_of("mrg"), "success");
    assert_eq!(st_of("pf"), "skipped");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_workflow_http_request_blocks_ssrf_and_sanitizes_upstream_errors() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (addr, server) = spawn_502_server(hits.clone()).await;

    let tmp_dir = std::env::temp_dir().join(format!("strmflow_wf_ssrf_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("wf.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let wf = WorkflowDefinition {
        id: "wf-http-ssrf".into(),
        name: "HTTP SSRF Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "req",
                "http_request",
                "HTTP Request",
                json!({
                    "url": format!("http://127.0.0.1:{}/probe", addr.port()),
                    "method": "GET"
                }),
            ),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "req")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Strict policy rejects loopback before connecting
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    let req_run1 = rec.node_runs.iter().find(|r| r.node_id == "req").unwrap();
    assert_eq!(req_run1.status, "failed");
    assert!(req_run1.error.as_deref().unwrap_or("").contains("禁止访问"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Non-2xx error must NOT leak upstream response body
    coord.dispatcher.update_outbound_policy(false, &[]);
    let rec2 = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert!(hits.load(Ordering::SeqCst) >= 1);
    let req_run = rec2.node_runs.iter().find(|r| r.node_id == "req").unwrap();
    assert_eq!(req_run.status, "failed");
    let err_msg = req_run.error.as_deref().unwrap_or("");
    assert!(err_msg.contains("502"));
    assert!(!err_msg.contains("TOP_SECRET_WORKFLOW_UPSTREAM_BODY_7777"));

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_dispatch_internal_event_skips_duplicate_running_workflow() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_event_skip_test_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_event_skip".into(),
        name: "EventSkipWf".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "tok".into(),
        nodes: vec![
            mk_node(
                "ev_trig",
                "trigger_event",
                "Event Trigger",
                json!({
                    "event_type": "sync_completed",
                    "drive_id": "drv_wf_skip"
                }),
            ),
            mk_node("noop_delay", "delay", "Zero Delay", json!({"seconds": 0})),
        ],
        edges: vec![mk_edge("e1", "ev_trig", "out", "noop_delay")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // While the workflow is already marked running, dispatch_internal_event must skip it.
    assert!(coord.try_mark_workflow_running(&wf.id));
    let mut log_rx = coord.log_tx.subscribe();

    dispatch_internal_event(
        coord.clone(),
        "sync_completed",
        Some("drv_wf_skip".into()),
        None,
        json!({"attempt": 1}),
    );

    // Direct concurrent execution must also fail-fast with duplicate-run error.
    let dup_err = execute_workflow(
        &coord,
        &wf,
        "DirectDupTest",
        vec!["ev_trig".into()],
        json!({}),
    )
    .await
    .unwrap_err();
    assert!(dup_err.to_string().contains("正在运行中"));

    // Deterministically drain the detached dispatch_internal_event task and verify no run was recorded.
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "detached dispatch_internal_event task should complete"
    );
    assert!(
        db.list_workflow_runs(&wf.id, 10).await.unwrap().is_empty(),
        "duplicate dispatch_internal_event while workflow is running must be skipped"
    );

    // Once unmarked, dispatch_internal_event executes the workflow cleanly once.
    coord.unmark_workflow_running(&wf.id);
    dispatch_internal_event(
        coord.clone(),
        "sync_completed",
        Some("drv_wf_skip".into()),
        None,
        json!({"attempt": 2}),
    );

    // Deterministically wait for the completion log event emitted by execute_workflow.
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match log_rx.recv().await {
                Ok(ev)
                    if ev.scope == "Workflow"
                        && ev.message.contains("EventSkipWf")
                        && ev.message.contains("执行结束") =>
                {
                    break
                }
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    panic!("log channel closed unexpectedly")
                }
            }
        }
    })
    .await
    .expect("workflow dispatched via dispatch_internal_event must complete");

    let runs = db.list_workflow_runs(&wf.id, 10).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "success");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_event_driven_parallel_branches_and_merge_barrier() {
    let (tmp_dir, db, coord) = make_test_coord("parallel_dag");

    let hit_times: Arc<Mutex<HashMap<String, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let times_srv = Arc::clone(&hit_times);
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let times_srv = Arc::clone(&times_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                times_srv.lock().unwrap().insert(path, Instant::now());
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .await;
            });
        }
    });

    let wf = WorkflowDefinition {
        id: "wf_parallel_dag".into(),
        name: "ParallelEventDriven".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("fast_a", "delay", "Fast A", json!({"seconds": 0.05})),
            mk_node(
                "after_a",
                "http_request",
                "After A",
                json!({"url": format!("http://127.0.0.1:{}/after_a", addr.port()), "method": "GET"}),
            ),
            mk_node("slow_b", "delay", "Slow B", json!({"seconds": 2})),
            mk_node(
                "after_b",
                "http_request",
                "After B",
                json!({"url": format!("http://127.0.0.1:{}/after_b", addr.port()), "method": "GET"}),
            ),
            mk_node("mrg", "merge", "Merge", json!({})),
            mk_node(
                "after_mrg",
                "http_request",
                "After Merge",
                json!({"url": format!("http://127.0.0.1:{}/after_merge", addr.port()), "method": "GET"}),
            ),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "fast_a"),
            mk_edge("e2", "fast_a", "out", "after_a"),
            mk_edge("e3", "trig", "out", "slow_b"),
            mk_edge("e4", "slow_b", "out", "after_b"),
            mk_edge("e5", "after_a", "out", "mrg"),
            mk_edge("e6", "after_b", "out", "mrg"),
            mk_edge("e7", "mrg", "out", "after_mrg"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec.status, "success");

    let times = hit_times.lock().unwrap();
    let t_a = times.get("/after_a").copied().expect("after_a must run");
    let t_b = times.get("/after_b").copied().expect("after_b must run");
    let t_m = times
        .get("/after_merge")
        .copied()
        .expect("after_merge must run");

    assert!(
        t_b > t_a && t_b.duration_since(t_a) >= Duration::from_millis(1200),
        "branch A downstream must start long before 2s branch B finishes (delta={:?})",
        t_b.saturating_duration_since(t_a)
    );
    assert!(
        t_m >= t_b && t_m >= t_a,
        "merge node must wait until both branch A and branch B complete"
    );

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_parallel_branch_stop_failure_allows_surviving_branch_to_reach_merge() {
    let (tmp_dir, db, coord) = make_test_coord("partial_merge");

    let mut failing_branch = mk_node("bad_branch", "nonexistent_kind", "Bad Branch", json!({}));
    failing_branch.on_error = WorkflowErrorPolicy::Stop;

    let wf = WorkflowDefinition {
        id: "wf_partial_merge".into(),
        name: "WF {{payload}}".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            failing_branch,
            mk_node("bad_after", "delay", "Bad After", json!({"seconds": 0})),
            mk_node("good_branch", "delay", "Good Branch", json!({"seconds": 0})),
            mk_node("mrg", "merge", "Merge", json!({})),
            mk_node(
                "nt",
                "notify_message",
                "Notify",
                json!({"title": "{{workflow_name}}", "body": "{{summary}}"}),
            ),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "bad_branch"),
            mk_edge("e2", "bad_branch", "out", "bad_after"),
            mk_edge("e3", "bad_after", "out", "mrg"),
            mk_edge("e4", "trig", "out", "good_branch"),
            mk_edge("e5", "good_branch", "out", "mrg"),
            mk_edge("e6", "mrg", "out", "nt"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(
        &coord,
        &wf,
        "Manual",
        vec!["trig".into()],
        json!({"secret": "do-not-expand"}),
    )
    .await
    .unwrap();

    assert_eq!(rec.status, "partial");
    let st_of = |id: &str| {
        rec.node_runs
            .iter()
            .find(|r| r.node_id == id)
            .map(|r| r.status.as_str())
            .unwrap()
    };
    assert_eq!(st_of("trig"), "success");
    assert_eq!(st_of("bad_branch"), "failed");
    assert_eq!(st_of("bad_after"), "skipped");
    assert_eq!(st_of("good_branch"), "success");
    assert_eq!(st_of("mrg"), "success");
    let nt_run = rec.node_runs.iter().find(|r| r.node_id == "nt").unwrap();
    assert_eq!(nt_run.status, "success");
    assert!(
        nt_run.summary.contains("WF {{payload}}") && !nt_run.summary.contains("do-not-expand"),
        "workflow name placeholder must not double-expand payload: {}",
        nt_run.summary
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_execute_workflow_rejects_over_depth_dag_without_leaking_locks() {
    let (tmp_dir, db, coord) = make_test_coord("over_depth_reject");
    let nodes: Vec<_> = (0..130)
        .map(|i| {
            mk_node(
                &format!("n{i}"),
                "delay",
                &format!("N{i}"),
                json!({"seconds": 0}),
            )
        })
        .collect();
    let edges: Vec<_> = (0..129)
        .map(|i| {
            mk_edge(
                &format!("e{i}"),
                &format!("n{i}"),
                "out",
                &format!("n{}", i + 1),
            )
        })
        .collect();
    let wf = WorkflowDefinition {
        id: "wf_over_depth".into(),
        name: "OverDepth".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes,
        edges,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let err = execute_workflow(&coord, &wf, "Manual", vec!["n0".into()], json!({}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("最大执行深度"));
    assert!(db.list_workflow_runs(&wf.id, 5).await.unwrap().is_empty());
    assert!(coord.try_mark_workflow_running(&wf.id));
    coord.unmark_workflow_running(&wf.id);

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
