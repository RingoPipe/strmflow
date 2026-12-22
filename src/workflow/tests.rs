use super::executor::execute_workflow_with_node_concurrency;
use super::{dispatch_internal_event, execute_workflow, tick_cron_workflows};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use uuid::Uuid;

fn mk_node(id: &str, kind: &str, label: &str, config: serde_json::Value) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: label.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

fn mk_edge(id: &str, source: &str, source_port: &str, target: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: id.into(),
        source: source.into(),
        source_port: source_port.into(),
        target: target.into(),
    }
}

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

async fn spawn_502_server(
    hits: Arc<AtomicUsize>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            hits.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let body = "TOP_SECRET_WORKFLOW_UPSTREAM_BODY_7777";
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    (addr, handle)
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

    // 1. Strict policy rejects loopback before connecting
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    let req_run1 = rec.node_runs.iter().find(|r| r.node_id == "req").unwrap();
    assert_eq!(req_run1.status, "failed");
    assert!(req_run1
        .error
        .as_deref()
        .unwrap_or("")
        .contains("disallowed"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // 2. Non-2xx error must NOT leak upstream response body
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

    // 1. While the workflow is already marked running, dispatch_internal_event must skip it.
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

    // 2. Once unmarked, dispatch_internal_event executes the workflow cleanly once.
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

fn make_test_coord(prefix: &str) -> (std::path::PathBuf, Database, SyncCoordinator) {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_{}_{}",
        prefix,
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new_with_policy(false, &[]).unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    (tmp_dir, db, coord)
}

async fn wait_for_workflow_job_id(coord: &SyncCoordinator, wf_id: &str) -> String {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == wf_id)
            {
                assert!(job.can_pause, "workflow job must allow pause");
                assert!(job.can_cancel, "workflow job must allow cancel");
                return job.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("workflow job did not appear in active_jobs")
}

async fn wait_for_workflow_job_condition<F>(
    coord: &SyncCoordinator,
    wf_id: &str,
    desc: &str,
    mut predicate: F,
) where
    F: FnMut(&crate::models::ActiveJob) -> bool,
{
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == wf_id)
            {
                if predicate(&job) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for workflow job condition: {}", desc));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_cancel_interrupts_long_delay_and_releases_lock() {
    let (tmp_dir, db, coord) = make_test_coord("cancel_delay");

    let wf = WorkflowDefinition {
        id: "wf_cancel_delay".into(),
        name: "LongDelayCancel".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("wait", "delay", "HourDelay", json!({"seconds": 3600})),
            mk_node("after", "delay", "AfterDelay", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "wait"),
            mk_edge("e2", "wait", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    let job_id = wait_for_workflow_job_id(&coord, &wf.id).await;
    // Wait deterministically until the executor has spawned the HourDelay node
    wait_for_workflow_job_condition(&coord, &wf.id, "HourDelay node active", |job| {
        job.phase.contains("HourDelay")
    })
    .await;

    let t_cancel = Instant::now();
    coord.cancel_job(&job_id).unwrap();

    let rec = tokio::time::timeout(Duration::from_secs(1), handle)
        .await
        .expect("cancelled workflow must terminate within 1 second")
        .unwrap()
        .unwrap();
    assert!(t_cancel.elapsed() < Duration::from_secs(1));
    assert_eq!(rec.status, "cancelled");

    let wait_run = rec.node_runs.iter().find(|r| r.node_id == "wait").unwrap();
    assert_eq!(wait_run.status, "cancelled");
    let after_run = rec.node_runs.iter().find(|r| r.node_id == "after").unwrap();
    assert_eq!(after_run.status, "skipped");

    let persisted = db.list_workflow_runs(&wf.id, 10).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].status, "cancelled");

    // running_workflows lock must be released
    assert!(
        coord.try_mark_workflow_running(&wf.id),
        "running_workflows lock must be released after cancellation"
    );
    coord.unmark_workflow_running(&wf.id);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_pause_resume_and_cancel_while_paused() {
    let (tmp_dir, db, coord) = make_test_coord("pause_resume");

    let step1_entered = Arc::new(Notify::new());
    let step1_release = Arc::new(Notify::new());
    let step2_hits = Arc::new(AtomicUsize::new(0));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s1_enter = Arc::clone(&step1_entered);
    let s1_rel = Arc::clone(&step1_release);
    let s2_hits = Arc::clone(&step2_hits);
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let s1_enter = Arc::clone(&s1_enter);
            let s1_rel = Arc::clone(&s1_rel);
            let s2_hits = Arc::clone(&s2_hits);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /step1") {
                    s1_enter.notify_one();
                    s1_rel.notified().await;
                } else if req.starts_with("GET /step2") {
                    s2_hits.fetch_add(1, Ordering::SeqCst);
                }
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .await;
            });
        }
    });

    let wf = WorkflowDefinition {
        id: "wf_pause_resume".into(),
        name: "PauseResumeWf".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "step1",
                "http_request",
                "Step 1",
                json!({"url": format!("http://127.0.0.1:{}/step1", addr.port()), "method": "GET"}),
            ),
            mk_node(
                "step2",
                "http_request",
                "Step 2",
                json!({"url": format!("http://127.0.0.1:{}/step2", addr.port()), "method": "GET"}),
            ),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "step1"),
            mk_edge("e2", "step1", "out", "step2"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // 1. Pause holds newly ready step2 until resume_job is called
    let c1 = coord.clone();
    let w1 = wf.clone();
    let h1 = tokio::spawn(async move {
        execute_workflow(&c1, &w1, "Manual", vec!["trig".into()], json!({})).await
    });

    step1_entered.notified().await;
    let job_id_1 = wait_for_workflow_job_id(&coord, &wf.id).await;
    coord.pause_job(&job_id_1).unwrap();
    step1_release.notify_one();

    // Deterministically wait until step1 completes and the workflow enters paused state
    wait_for_workflow_job_condition(&coord, &wf.id, "paused after step1", |job| {
        job.phase == "工作流已暂停" && job.processed >= 2
    })
    .await;
    assert_eq!(
        step2_hits.load(Ordering::SeqCst),
        0,
        "newly ready step2 must remain held while workflow is paused"
    );

    coord.resume_job(&job_id_1).unwrap();
    let rec1 = tokio::time::timeout(Duration::from_secs(2), h1)
        .await
        .expect("resumed workflow must complete")
        .unwrap()
        .unwrap();
    assert_eq!(rec1.status, "success");
    assert_eq!(step2_hits.load(Ordering::SeqCst), 1);

    // 2. Cancel cleanly wakes a paused workflow
    step2_hits.store(0, Ordering::SeqCst);
    let c2 = coord.clone();
    let w2 = wf.clone();
    let h2 = tokio::spawn(async move {
        execute_workflow(&c2, &w2, "Manual", vec!["trig".into()], json!({})).await
    });

    step1_entered.notified().await;
    let job_id_2 = wait_for_workflow_job_id(&coord, &wf.id).await;
    coord.pause_job(&job_id_2).unwrap();
    step1_release.notify_one();

    wait_for_workflow_job_condition(&coord, &wf.id, "paused before cancel", |job| {
        job.phase == "工作流已暂停" && job.processed >= 2
    })
    .await;
    assert_eq!(step2_hits.load(Ordering::SeqCst), 0);

    coord.cancel_job(&job_id_2).unwrap();
    let rec2 = tokio::time::timeout(Duration::from_secs(1), h2)
        .await
        .expect("cancel_job must wake paused workflow cleanly")
        .unwrap()
        .unwrap();
    assert_eq!(rec2.status, "cancelled");
    assert_eq!(step2_hits.load(Ordering::SeqCst), 0);
    let step2_run = rec2
        .node_runs
        .iter()
        .find(|r| r.node_id == "step2")
        .unwrap();
    assert_eq!(step2_run.status, "skipped");
    assert!(coord.try_mark_workflow_running(&wf.id));
    coord.unmark_workflow_running(&wf.id);

    server.abort();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_per_node_timeout_respects_error_policy() {
    let (tmp_dir, db, coord) = make_test_coord("node_timeout");

    // 1. Stop policy skips downstream after timeout
    let mut slow_stop = mk_node(
        "slow",
        "delay",
        "Slow Node",
        json!({"seconds": 10, "timeout_secs": 0.1}),
    );
    slow_stop.on_error = WorkflowErrorPolicy::Stop;
    let wf_stop = WorkflowDefinition {
        id: "wf_timeout_stop".into(),
        name: "TimeoutStop".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            slow_stop,
            mk_node("next", "delay", "Downstream", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "slow"),
            mk_edge("e2", "slow", "out", "next"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_stop).await.unwrap();

    let t0 = Instant::now();
    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert!(t0.elapsed() < Duration::from_secs(1));
    let slow_run = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "slow")
        .unwrap();
    assert_eq!(slow_run.status, "failed");
    assert!(slow_run.error.as_deref().unwrap_or("").contains("timeout"));
    let next_run = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "next")
        .unwrap();
    assert_eq!(next_run.status, "skipped");

    // 2. Continue policy allows downstream to run after timeout
    let mut slow_cont = mk_node(
        "slow",
        "delay",
        "Slow Node",
        json!({"seconds": 10, "timeout_secs": 0.1}),
    );
    slow_cont.on_error = WorkflowErrorPolicy::Continue;
    let wf_cont = WorkflowDefinition {
        id: "wf_timeout_cont".into(),
        name: "TimeoutContinue".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            slow_cont,
            mk_node("next", "delay", "Downstream", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "slow"),
            mk_edge("e2", "slow", "out", "next"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_cont).await.unwrap();

    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "slow")
            .unwrap()
            .status,
        "failed"
    );
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "next")
            .unwrap()
            .status,
        "success"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

async fn spawn_concurrency_tracking_server(
    hold: Duration,
) -> (
    std::net::SocketAddr,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let total_hits = Arc::new(AtomicUsize::new(0));

    let a_srv = Arc::clone(&active);
    let m_srv = Arc::clone(&max_active);
    let t_srv = Arc::clone(&total_hits);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let a = Arc::clone(&a_srv);
            let m = Arc::clone(&m_srv);
            let t = Arc::clone(&t_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let cur = a.fetch_add(1, Ordering::SeqCst) + 1;
                m.fetch_max(cur, Ordering::SeqCst);
                t.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(hold).await;
                a.fetch_sub(1, Ordering::SeqCst);
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok",
                    )
                    .await;
            });
        }
    });
    (addr, active, max_active, total_hits, handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_per_workflow_node_semaphore_caps_concurrency() {
    let (tmp_dir, db, coord) = make_test_coord("node_sem");
    let (addr, _active, max_active, total_hits, server) =
        spawn_concurrency_tracking_server(Duration::from_millis(80)).await;

    let mut nodes = vec![mk_node("trig", "trigger_manual", "Manual", json!({}))];
    let mut edges = Vec::new();
    for i in 0..6 {
        let nid = format!("req_{}", i);
        nodes.push(mk_node(
            &nid,
            "http_request",
            &nid,
            json!({"url": format!("http://127.0.0.1:{}/n/{}", addr.port(), i), "method": "GET"}),
        ));
        edges.push(mk_edge(&format!("e_in_{}", i), "trig", "out", &nid));
        edges.push(mk_edge(&format!("e_out_{}", i), &nid, "out", "mrg"));
    }
    nodes.push(mk_node("mrg", "merge", "Merge", json!({})));

    let wf = WorkflowDefinition {
        id: "wf_node_sem".into(),
        name: "NodeSemaphoreCap".into(),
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

    let rec = execute_workflow_with_node_concurrency(
        &coord,
        &wf,
        "Manual",
        vec!["trig".into()],
        json!({}),
        2,
    )
    .await
    .unwrap();
    assert_eq!(rec.status, "success");
    assert_eq!(total_hits.load(Ordering::SeqCst), 6);
    assert!(
        max_active.load(Ordering::SeqCst) <= 2,
        "in-flight nodes exceeded per-workflow cap: {}",
        max_active.load(Ordering::SeqCst)
    );

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_coordinator_workflow_semaphore_caps_event_and_cron_fanout() {
    let (tmp_dir, db, base_coord) = make_test_coord("coord_sem");
    let coord = base_coord.with_workflow_concurrency(2);
    let (addr, _active, max_active, total_hits, server) =
        spawn_concurrency_tracking_server(Duration::from_millis(100)).await;

    // 1. Burst via dispatch_internal_event across 5 matching workflows
    for i in 0..5 {
        let wf = WorkflowDefinition {
            id: format!("wf_ev_cap_{}", i),
            name: format!("EvCap{}", i),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node(
                    "ev",
                    "trigger_event",
                    "Event",
                    json!({"event_type": "sync_completed"}),
                ),
                mk_node(
                    "req",
                    "http_request",
                    "Req",
                    json!({"url": format!("http://127.0.0.1:{}/ev/{}", addr.port(), i), "method": "GET"}),
                ),
            ],
            edges: vec![mk_edge("e1", "ev", "out", "req")],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_workflow(&wf).await.unwrap();
    }

    dispatch_internal_event(coord.clone(), "sync_completed", None, None, json!({}));

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let mut done = 0usize;
            for i in 0..5 {
                if db
                    .list_workflow_runs(&format!("wf_ev_cap_{}", i), 5)
                    .await
                    .map(|r| r.iter().any(|run| run.status != "running"))
                    .unwrap_or(false)
                {
                    done += 1;
                }
            }
            if done == 5 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("all 5 event workflows must complete");

    assert_eq!(total_hits.load(Ordering::SeqCst), 5);
    assert!(
        max_active.load(Ordering::SeqCst) <= 2,
        "event fan-out exceeded coordinator workflow cap: {}",
        max_active.load(Ordering::SeqCst)
    );

    // 2. Burst via tick_cron_workflows across 5 matching workflows
    max_active.store(0, Ordering::SeqCst);
    total_hits.store(0, Ordering::SeqCst);
    for i in 0..5 {
        let wf = WorkflowDefinition {
            id: format!("wf_cron_cap_{}", i),
            name: format!("CronCap{}", i),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node("cr", "trigger_cron", "Cron", json!({"cron": "* * * * *"})),
                mk_node(
                    "req",
                    "http_request",
                    "Req",
                    json!({"url": format!("http://127.0.0.1:{}/cron/{}", addr.port(), i), "method": "GET"}),
                ),
            ],
            edges: vec![mk_edge("e1", "cr", "out", "req")],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_workflow(&wf).await.unwrap();
    }

    let mut fired_minutes = HashMap::new();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut cron_tasks = tokio::task::JoinSet::new();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;

    tokio::time::timeout(Duration::from_secs(5), async {
        while cron_tasks.join_next().await.is_some() {}
    })
    .await
    .expect("all 5 cron workflows must complete");

    assert_eq!(total_hits.load(Ordering::SeqCst), 5);
    assert!(
        max_active.load(Ordering::SeqCst) <= 2,
        "cron fan-out exceeded coordinator workflow cap: {}",
        max_active.load(Ordering::SeqCst)
    );

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_engine_node_timeouts_are_opt_in() {
    use super::nodes::resolve_node_timeout;

    for kind in [
        "drive_pull_tree",
        "drive_incremental",
        "drive_dedupe",
        "task_sync",
    ] {
        let default_node = mk_node("n1", kind, kind, json!({}));
        assert_eq!(
            resolve_node_timeout(&default_node),
            None,
            "engine node '{}' should have opt-in (None) timeout by default",
            kind
        );

        let custom_node = mk_node("n2", kind, kind, json!({ "timeout_secs": 45 }));
        assert_eq!(
            resolve_node_timeout(&custom_node),
            Some(Duration::from_secs(45)),
            "engine node '{}' should honor explicit timeout_secs",
            kind
        );
    }

    let http_node = mk_node("h1", "http_request", "HTTP", json!({}));
    assert_eq!(
        resolve_node_timeout(&http_node),
        Some(Duration::from_secs(120))
    );
    let cond_node = mk_node("c1", "condition", "Cond", json!({}));
    assert_eq!(
        resolve_node_timeout(&cond_node),
        Some(Duration::from_secs(30))
    );
}

#[tokio::test]
async fn test_job_control_link_child_and_active_job_guard_drop_cancels() {
    use crate::engine::JobControl;

    let parent = Arc::new(JobControl::new());
    let child = Arc::new(JobControl::new());
    let grandchild = Arc::new(JobControl::new());
    parent.link_child(&child);
    child.link_child(&grandchild);

    assert!(!child.is_cancelled());
    assert!(!grandchild.is_cancelled());

    let child_waiter = {
        let c = Arc::clone(&child);
        tokio::spawn(async move {
            c.cancelled().await;
        })
    };

    parent.cancel();
    assert!(child.is_cancelled());
    assert!(grandchild.is_cancelled());
    tokio::time::timeout(Duration::from_millis(200), child_waiter)
        .await
        .expect("child cancelled() waiter must wake promptly")
        .unwrap();

    // Linking a child to an already-cancelled parent must cancel immediately (no TOCTOU gap).
    let late_child = Arc::new(JobControl::new());
    parent.link_child(&late_child);
    assert!(late_child.is_cancelled());

    // Dropping an ActiveJobGuard must cancel its JobControl and linked children.
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_guard_drop_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let guard = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Running");
    let guard_ctrl = guard.control();
    let linked_child = Arc::new(JobControl::new());
    guard_ctrl.link_child(&linked_child);
    assert!(!guard_ctrl.is_cancelled());
    assert!(!linked_child.is_cancelled());

    drop(guard);
    assert!(guard_ctrl.is_cancelled());
    assert!(linked_child.is_cancelled());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[derive(Clone)]
struct GatedDriveStubState {
    files_arrived: Arc<Notify>,
    files_proceed: Arc<Notify>,
    patch_arrived: Arc<Notify>,
    patch_proceed: Arc<Notify>,
    file_by_id_arrived: Arc<Notify>,
    file_by_id_proceed: Arc<Notify>,
}

struct GatedDriveFixture {
    coord: SyncCoordinator,
    strm_dir: std::path::PathBuf,
    stub: GatedDriveStubState,
    srv_handle: tokio::task::JoinHandle<()>,
    tmp_dir: std::path::PathBuf,
}

impl GatedDriveFixture {
    async fn start(prefix: &str, drive_id: &str, task_id: &str) -> Self {
        use crate::models::{
            CloudLinkType, DriveRecord, GoogleAccount, GoogleAuthType, MetaConflictPolicy,
            MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
        };
        use axum::{
            extract::{Path as AxumPath, State},
            routing::get,
            Json, Router,
        };

        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_wf_{}_{}",
            prefix,
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();

        let stub = GatedDriveStubState {
            files_arrived: Arc::new(Notify::new()),
            files_proceed: Arc::new(Notify::new()),
            patch_arrived: Arc::new(Notify::new()),
            patch_proceed: Arc::new(Notify::new()),
            file_by_id_arrived: Arc::new(Notify::new()),
            file_by_id_proceed: Arc::new(Notify::new()),
        };

        let app = Router::new()
            .route(
                "/drive/v3/changes/startPageToken",
                get(|| async { Json(json!({ "startPageToken": "tok_stub_1" })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async { Json(json!({ "changes": [], "newStartPageToken": "tok_stub_1" })) }),
            )
            .route(
                "/drive/v3/files",
                get(|State(st): State<GatedDriveStubState>| async move {
                    st.files_arrived.notify_one();
                    st.files_proceed.notified().await;
                    Json(json!({ "files": [] }))
                }),
            )
            .route(
                "/drive/v3/files/:id",
                get(
                    |State(st): State<GatedDriveStubState>, AxumPath(_id): AxumPath<String>| async move {
                        st.file_by_id_arrived.notify_one();
                        st.file_by_id_proceed.notified().await;
                        "<movie><title>Stub</title></movie>"
                    },
                )
                .patch(
                    |State(st): State<GatedDriveStubState>, AxumPath(id): AxumPath<String>| async move {
                        st.patch_arrived.notify_one();
                        st.patch_proceed.notified().await;
                        Json(json!({ "id": id }))
                    },
                ),
            )
            .with_state(stub.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
        let acc_id = format!("acc_{}", drive_id);
        gdrive.seed_access_token(&acc_id, "mock_wf_lock_token");
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher).with_disk_logging_disabled();

        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: "WfLockAcc".into(),
            email: "wflock@test.local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(100.0),
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        coord.db.upsert_account(&acc).await.unwrap();

        let drv = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc_id,
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "LockDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_stub_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        coord.db.upsert_drive(&drv).await.unwrap();

        let task = SyncTask {
            id: task_id.into(),
            name: format!("Task-{}", task_id),
            enabled: true,
            drive_id: drive_id.into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "fld_movies".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 1,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: "http://127.0.0.1:5244/d".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv,.mp4".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: false,
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        };
        coord.db.upsert_task(&task).await.unwrap();

        let fixture = Self {
            coord,
            strm_dir,
            stub,
            srv_handle,
            tmp_dir,
        };
        fixture.seed_drive_nodes(drive_id).await;
        fixture
    }

    async fn seed_drive_nodes(&self, drive_id: &str) {
        use crate::models::CloudNode;

        let drv = self.coord.db.get_drive(drive_id).await.unwrap().unwrap();
        let nodes = vec![
            CloudNode {
                id: "fld_movies".into(),
                drive_id: drive_id.into(),
                parent_id: drive_id.into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_dup_1".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "md5_same".into(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_dup_2".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "md5_same".into(),
                modified_time: 1_700_000_001,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "meta_1".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 35,
                md5_checksum: "md5_nfo".into(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        self.coord
            .db
            .replace_drive_tree(&drv, &nodes)
            .await
            .unwrap();
    }

    async fn cleanup(self) {
        self.srv_handle.abort();
        self.coord.shutdown_log_writer().await;
        drop(self.coord);
        let _ = std::fs::remove_dir_all(&self.tmp_dir);
    }
}

#[tokio::test]
async fn test_real_drive_pull_tree_cancel_and_timeout_release_maintenance_lock() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;

    let drive_id = "real_pull_lock_drv";
    let fx = GatedDriveFixture::start("real_pull_lock", drive_id, "task_pull_unused").await;
    let maint_lock = fx.coord.maintenance_lock_for_drive(drive_id);

    // Mid-flight workflow cancel holds maintenance_lock until pull workers exit, then releases it.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_cancel",
            "drive_pull_tree",
            "Pull Cancel",
            json!({ "drive_id": drive_id }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.files_arrived.notified())
            .await
            .expect("drive_pull_tree should reach /drive/v3/files gate");
        assert!(
            maint_lock.try_lock().is_err(),
            "drive_pull_tree must hold maintenance_lock while listing files"
        );

        wf_ctrl.cancel();
        fx.stub.files_proceed.notify_one();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_pull_tree must finish teardown")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Opt-in timeout_secs cancels drive_pull_tree cooperatively and releases maintenance_lock.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_timeout",
            "drive_pull_tree",
            "Pull Timeout",
            json!({ "drive_id": drive_id, "timeout_secs": 0.08 }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            wf_ctrl,
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.files_arrived.notified())
            .await
            .expect("timed-out drive_pull_tree should reach /drive/v3/files gate");
        assert!(maint_lock.try_lock().is_err());

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_pull_tree must exit cooperatively")
            .unwrap();
        fx.stub.files_proceed.notify_one();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Pre-lock wait on a held maintenance_lock cancels promptly.
    {
        let _held_guard = maint_lock.lock().await;
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_prelock",
            "drive_pull_tree",
            "Pull Prelock",
            json!({ "drive_id": drive_id }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullPrelockWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::task::yield_now().await;
        wf_ctrl.cancel();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("drive_pull_tree waiting on maint_lock must cancel promptly")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    fx.cleanup().await;
}

#[tokio::test]
async fn test_real_drive_dedupe_cancel_and_timeout_preserve_and_release_maintenance_lock() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;

    let drive_id = "real_dedupe_lock_drv";
    let fx = GatedDriveFixture::start("real_dedupe_lock", drive_id, "task_dedupe_unused").await;
    let maint_lock = fx.coord.maintenance_lock_for_drive(drive_id);

    // Workflow cancel must not drop drive_dedupe mid-flight while PATCH worker is still running.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_dedupe_cancel",
            "drive_dedupe",
            "Dedupe Cancel",
            json!({ "drive_id": drive_id, "dry_run": false, "concurrency": 1 }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealDedupeWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.patch_arrived.notified())
            .await
            .expect("drive_dedupe should reach PATCH gate");
        assert!(maint_lock.try_lock().is_err());

        wf_ctrl.cancel();
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(
            maint_lock.try_lock().is_err(),
            "maintenance_lock must stay held until drive_dedupe worker finishes teardown"
        );

        fx.stub.patch_proceed.notify_one();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_dedupe must finish after gate release")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Re-seed duplicate files and verify timeout_secs preserves maintenance_lock until teardown.
    fx.seed_drive_nodes(drive_id).await;
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_dedupe_timeout",
            "drive_dedupe",
            "Dedupe Timeout",
            json!({
                "drive_id": drive_id,
                "dry_run": false,
                "concurrency": 1,
                "timeout_secs": 0.05
            }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealDedupeTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            wf_ctrl,
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.patch_arrived.notified())
            .await
            .expect("timed-out drive_dedupe should reach PATCH gate");
        assert!(maint_lock.try_lock().is_err());

        // Wait until the timeout cancels the linked drive_dedupe job before releasing the gate.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let job_id = fx
                    .coord
                    .list_active_jobs()
                    .into_iter()
                    .find(|j| j.kind == "drive_dedupe")
                    .map(|j| j.id);
                if let Some(jid) = job_id {
                    if fx
                        .coord
                        .get_job_control(&jid)
                        .is_some_and(|c| c.is_cancelled())
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("timeout_secs should cooperatively cancel the linked drive_dedupe job");

        assert!(
            maint_lock.try_lock().is_err(),
            "maintenance_lock must stay held during cooperative timeout teardown"
        );

        fx.stub.patch_proceed.notify_one();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_dedupe must finish after gate release")
            .unwrap();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    fx.cleanup().await;
}

#[tokio::test]
async fn test_real_task_sync_cancel_and_timeout_release_strm_dir_locks() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;
    use futures::FutureExt;

    let drive_id = "real_task_lock_drv";
    let task_id = "real_task_lock_t1";
    let fx = GatedDriveFixture::start("real_task_lock", drive_id, task_id).await;
    let strm_roots = vec![fx.strm_dir.clone()];

    // Pre-lock cancel and timeout while strm_dir_locks is held by another operation.
    {
        let held_fs = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .await
            .unwrap();

        let wf_ctrl = Arc::new(JobControl::new());
        let cancel_node = mk_node(
            "n_task_prelock_cancel",
            "task_sync",
            "Task Prelock Cancel",
            json!({ "task_id": task_id, "mode": "full_tree", "dry_run": false }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskPrelockWF".into(),
            "Manual".into(),
            cancel_node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));
        tokio::task::yield_now().await;
        wf_ctrl.cancel();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("task_sync waiting on strm_dir_locks must cancel promptly")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());

        let timeout_node = mk_node(
            "n_task_prelock_timeout",
            "task_sync",
            "Task Prelock Timeout",
            json!({
                "task_id": task_id,
                "mode": "full_tree",
                "dry_run": false,
                "timeout_secs": 0.05
            }),
        );
        let res_to = tokio::time::timeout(
            Duration::from_secs(5),
            execute_single_node(
                fx.coord.clone(),
                "RealTaskPrelockTimeoutWF".into(),
                "Manual".into(),
                timeout_node,
                UpstreamContext::default(),
                Arc::new(JobControl::new()),
            ),
        )
        .await
        .expect("task_sync waiting on strm_dir_locks must time out cleanly");
        assert_eq!(res_to.run.status, "failed");
        assert!(res_to.run.error.as_deref().unwrap_or("").contains("超时"));
        assert!(fx.coord.list_active_jobs().is_empty());
        drop(held_fs);
    }

    // Mid-flight cancel during Drive API metadata download exits cleanly and leaves strm_dir_locks free.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_task_mid_cancel",
            "task_sync",
            "Task Mid Cancel",
            json!({ "task_id": task_id, "mode": "full_tree", "dry_run": false }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskMidCancelWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(
            Duration::from_secs(5),
            fx.stub.file_by_id_arrived.notified(),
        )
        .await
        .expect("task_sync should reach metadata download gate");
        wf_ctrl.cancel();
        fx.stub.file_by_id_proceed.notify_one();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled task_sync must exit cooperatively")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());
        let immediate_guard = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .now_or_never();
        assert!(
            immediate_guard.is_some(),
            "strm_dir_locks must be released after task_sync cancellation"
        );
    }

    // Mid-flight timeout_secs during metadata download exits cleanly and releases strm_dir_locks.
    {
        let _ = std::fs::remove_file(fx.strm_dir.join("Movie.nfo"));
        let node = mk_node(
            "n_task_mid_timeout",
            "task_sync",
            "Task Mid Timeout",
            json!({
                "task_id": task_id,
                "mode": "full_tree",
                "dry_run": false,
                "timeout_secs": 0.05
            }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskMidTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::new(JobControl::new()),
        ));

        tokio::time::timeout(
            Duration::from_secs(5),
            fx.stub.file_by_id_arrived.notified(),
        )
        .await
        .expect("timed-out task_sync should reach metadata download gate");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let job_id = fx
                    .coord
                    .list_active_jobs()
                    .into_iter()
                    .find(|j| j.kind == "task_sync")
                    .map(|j| j.id);
                if let Some(jid) = job_id {
                    if fx
                        .coord
                        .get_job_control(&jid)
                        .is_some_and(|c| c.is_cancelled())
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("timeout_secs should cooperatively cancel the linked task_sync job");
        fx.stub.file_by_id_proceed.notify_one();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out task_sync must exit cooperatively")
            .unwrap();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(fx.coord.list_active_jobs().is_empty());
        let immediate_guard = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .now_or_never();
        assert!(
            immediate_guard.is_some(),
            "strm_dir_locks must be released after task_sync timeout"
        );
    }

    fx.cleanup().await;
}

#[tokio::test]
async fn test_pause_as_final_node_completes_does_not_hang() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_pause_final_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let wf = WorkflowDefinition {
        id: "wf_pause_final".into(),
        name: "Pause Final Node Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "final_delay",
                "delay",
                "Final Delay",
                json!({"seconds": 0.15}),
            ),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "final_delay")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_c = coord.clone();
    let wf_c = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(&coord_c, &wf_c, "Manual", vec!["trig".into()], json!({})).await
    });

    // Wait until the workflow job is active, then pause while the final node is in flight.
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(j) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == "wf_pause_final")
            {
                break j.id;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("workflow job should become active");

    // Wait until `final_delay` is actively executing, then pause the workflow.
    wait_for_workflow_job_condition(&coord, "wf_pause_final", "Final Delay active", |job| {
        job.phase.contains("Final Delay")
    })
    .await;
    coord.pause_job(&job_id).unwrap();

    let rec = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("workflow must NOT hang when paused as the final node completes")
        .unwrap()
        .unwrap();

    assert_eq!(rec.status, "success");
    assert_eq!(
        rec.node_runs
            .iter()
            .find(|r| r.node_id == "final_delay")
            .map(|r| r.status.as_str()),
        Some("success")
    );
    assert!(
        !coord.has_active_work(),
        "workflow guards and active job must be released after completion"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_panicked_join_set_node_recorded_as_failed_and_propagates_policy() {
    let tmp_dir =
        std::env::temp_dir().join(format!("strmflow_wf_panic_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // 1. Panicked node with WorkflowErrorPolicy::Stop -> failed node, downstream skipped, partial run.
    let wf_stop = WorkflowDefinition {
        id: "wf_panic_stop".into(),
        name: "Panic Stop".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "boom",
                "test_panic",
                "Boom Node",
                json!({"message": "kaboom stop"}),
            ),
            mk_node("after", "delay", "After", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "boom"),
            mk_edge("e2", "boom", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_stop).await.unwrap();

    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(
        rec_stop.status, "partial",
        "panicked node must NOT produce false success"
    );
    let boom_run = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "boom")
        .expect("panicked node must have a WorkflowNodeRun record");
    assert_eq!(boom_run.status, "failed");
    assert!(
        boom_run.error.as_deref().unwrap_or("").contains("panic"),
        "expected panic error message, got {:?}",
        boom_run.error
    );
    assert_eq!(
        rec_stop
            .node_runs
            .iter()
            .find(|r| r.node_id == "after")
            .map(|r| r.status.as_str()),
        Some("skipped")
    );

    // 2. Panicked node with WorkflowErrorPolicy::Continue -> failed node, downstream still runs.
    let mut boom_continue = mk_node(
        "boom",
        "test_panic",
        "Boom Continue",
        json!({"message": "kaboom continue"}),
    );
    boom_continue.on_error = WorkflowErrorPolicy::Continue;
    let wf_cont = WorkflowDefinition {
        id: "wf_panic_cont".into(),
        name: "Panic Continue".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            boom_continue,
            mk_node("after", "delay", "After", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "boom"),
            mk_edge("e2", "boom", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_cont).await.unwrap();

    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "boom")
            .map(|r| r.status.as_str()),
        Some("failed")
    );
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "after")
            .map(|r| r.status.as_str()),
        Some("success")
    );

    // 3. Single panicked entry node -> overall workflow status is "failed".
    let wf_only = WorkflowDefinition {
        id: "wf_panic_only".into(),
        name: "Panic Only".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node(
            "boom",
            "test_panic",
            "Only Boom",
            json!({"message": "kaboom only"}),
        )],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only).await.unwrap();

    let rec_only = execute_workflow(&coord, &wf_only, "Manual", vec!["boom".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_only.status, "failed");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dispatch_internal_event_gates_on_shutdown_and_drains_in_flight() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("event_shutdown.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let wf = WorkflowDefinition {
        id: "wf_event_shutdown".into(),
        name: "Event Shutdown Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "trig",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("delay", "delay", "Delay", json!({ "seconds": 0.15 })),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "delay")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Dispatch an internal event before shutdown and let it enter execution.
    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        Some("t1".into()),
        json!({}),
    );
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "workflow" && j.target_id == "wf_event_shutdown")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("pre-shutdown internal event workflow should start");

    // Broadcast shutdown and drain the in-flight tracked task.
    shutdown_tx.send(true).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "in-flight internal event workflow should drain cleanly"
    );
    let runs_after_first = db
        .list_workflow_runs("wf_event_shutdown", 10)
        .await
        .unwrap();
    assert_eq!(runs_after_first.len(), 1);

    // Dispatching after shutdown must not spawn any new workflow runs.
    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        Some("t1".into()),
        json!({}),
    );
    assert!(coord.drain_background_tasks(Duration::from_secs(1)).await);
    let runs_after_shutdown = db
        .list_workflow_runs("wf_event_shutdown", 10)
        .await
        .unwrap();
    assert_eq!(
        runs_after_shutdown.len(),
        1,
        "dispatch_internal_event must not spawn workflows after shutdown"
    );
}

#[tokio::test]
async fn test_workflow_sync_mount_drop_respects_stop_policy() {
    use crate::models::{DriveRecord, SyncTask};

    let (tmp_dir, db, coord) = make_test_coord("wf_sync_stop");
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_wf_stop".into(),
        account_id: "acc_unused".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "WfStopDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "task_wf_stop",
        "name": "StopMountTask",
        "enabled": true,
        "drive_id": "drv_wf_stop",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "local_mount_root": mount_dir.to_string_lossy(),
        "strm_output_dir": strm_dir.to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "custom",
        "meta_download_source": "local_mount",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_local",
        "mount_check_group_id": "missing_rule_stop",
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    db.upsert_task(&task).await.unwrap();

    let mut sync_node = mk_node(
        "inc",
        "drive_incremental",
        "Drive Sync",
        json!({"drive_id": "drv_wf_stop", "dry_run": false}),
    );
    sync_node.on_error = WorkflowErrorPolicy::Stop;

    let wf = WorkflowDefinition {
        id: "wf_sync_stop_policy".into(),
        name: "SyncStopPolicy".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            sync_node,
            mk_node("downstream", "delay", "Downstream", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "inc"),
            mk_edge("e2", "inc", "out", "downstream"),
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

    assert!(
        rec.status == "partial" || rec.status == "failed",
        "expected partial or failed run status, got {}",
        rec.status
    );
    let inc_run = rec.node_runs.iter().find(|r| r.node_id == "inc").unwrap();
    assert_eq!(inc_run.status, "failed");
    assert!(inc_run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("掉盘检测规则"));
    let ds_run = rec
        .node_runs
        .iter()
        .find(|r| r.node_id == "downstream")
        .unwrap();
    assert_eq!(ds_run.status, "skipped");

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_workflow_sync_failure_respects_continue_policy_and_prev_errors_empty() {
    use crate::models::SyncTask;

    let (tmp_dir, db, coord) = make_test_coord("wf_sync_continue");
    let media_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_sync_cont_media_{}",
        Uuid::new_v4().simple()
    ));
    let mount_dir = media_dir.join("mount");
    let strm_dir = media_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(strm_dir.join("stale1.strm"), "/mount/stale1.mkv").unwrap();
    std::fs::write(strm_dir.join("stale2.strm"), "/mount/stale2.mkv").unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "task_wf_cont",
        "name": "ContinueCircuitTask",
        "enabled": true,
        "drive_id": "",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "local_mount_root": mount_dir.to_string_lossy(),
        "strm_output_dir": strm_dir.to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "custom",
        "meta_download_source": "local_mount",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_local",
        "circuit_breaker_enabled": true,
        "max_delete_count": 1,
        "max_delete_ratio": 0.5,
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    db.upsert_task(&task).await.unwrap();

    let mut sync_node = mk_node(
        "sync",
        "task_sync",
        "Full Local Sync",
        json!({"task_id": "task_wf_cont", "mode": "full_local", "dry_run": false}),
    );
    sync_node.on_error = WorkflowErrorPolicy::Continue;

    let wf = WorkflowDefinition {
        id: "wf_sync_continue_policy".into(),
        name: "SyncContinuePolicy".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            sync_node,
            mk_node(
                "cond",
                "condition",
                "Check Prev Ok",
                json!({"rule": "prev_errors_empty"}),
            ),
            mk_node("on_ok", "delay", "On Ok", json!({"seconds": 0})),
            mk_node("on_err", "delay", "On Err", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "sync"),
            mk_edge("e2", "sync", "out", "cond"),
            mk_edge("e3", "cond", "true", "on_ok"),
            mk_edge("e4", "cond", "false", "on_err"),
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

    assert_eq!(rec.status, "partial");
    let sync_run = rec.node_runs.iter().find(|r| r.node_id == "sync").unwrap();
    assert_eq!(sync_run.status, "failed");
    assert!(sync_run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("触发删除熔断保护"));

    let cond_run = rec.node_runs.iter().find(|r| r.node_id == "cond").unwrap();
    assert_eq!(cond_run.status, "success");
    assert_eq!(cond_run.branch_taken.as_deref(), Some("false"));

    let on_ok_run = rec.node_runs.iter().find(|r| r.node_id == "on_ok").unwrap();
    assert_eq!(on_ok_run.status, "skipped");
    let on_err_run = rec
        .node_runs
        .iter()
        .find(|r| r.node_id == "on_err")
        .unwrap();
    assert_eq!(on_err_run.status, "success");

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&media_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dag_rclone_refresh_failure_respects_stop_and_continue_policies() {
    use axum::{http::StatusCode, routing::post, Router};

    let downstream_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/vfs/refresh",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "rclone failed") }),
        )
        .route(
            "/downstream",
            post({
                let hits = downstream_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_rclone_dag_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut app_cfg = db.load_config().unwrap();
    app_cfg.rclone_targets.push(crate::models::RcloneTarget {
        id: "rc_dag".into(),
        name: "DagRC".into(),
        enabled: true,
        host: format!("http://{}", addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    });
    db.save_config(&app_cfg).await.unwrap();

    let downstream_url = format!("http://{}/downstream", addr);
    let build_wf = |id: &str, policy: WorkflowErrorPolicy| {
        let mut rc_node = mk_node("rc", "rclone_refresh", "Refresh Rclone", json!({}));
        rc_node.on_error = policy;
        WorkflowDefinition {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node("trig", "trigger_manual", "Manual", json!({})),
                rc_node,
                mk_node(
                    "down",
                    "http_request",
                    "Downstream",
                    json!({"url": downstream_url, "method": "POST"}),
                ),
            ],
            edges: vec![
                mk_edge("e1", "trig", "out", "rc"),
                mk_edge("e2", "rc", "out", "down"),
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        }
    };

    let wf_stop = build_wf("wf_rc_stop", WorkflowErrorPolicy::Stop);
    db.upsert_workflow(&wf_stop).await.unwrap();
    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_stop.status, "partial");
    let rc_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "rc")
        .unwrap();
    assert_eq!(rc_stop.status, "failed");
    assert!(rc_stop.error.as_deref().unwrap_or("").contains("DagRC"));
    let down_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_stop.status, "skipped");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 0);

    let wf_cont = build_wf("wf_rc_continue", WorkflowErrorPolicy::Continue);
    db.upsert_workflow(&wf_cont).await.unwrap();
    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    let down_cont = rec_cont
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_cont.status, "success");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 1);

    let wf_only_rc = WorkflowDefinition {
        id: "wf_rc_only".into(),
        name: "Only RC".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node("rc", "rclone_refresh", "Refresh Rclone", json!({}))],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only_rc).await.unwrap();
    let rec_failed = execute_workflow(&coord, &wf_only_rc, "Manual", vec!["rc".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_failed.status, "failed");

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dag_notify_message_failure_respects_stop_and_continue_policies() {
    use axum::{http::StatusCode, routing::post, Router};

    let downstream_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/notify-fail",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "notify failed") }),
        )
        .route(
            "/downstream",
            post({
                let hits = downstream_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_notify_dag_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut app_cfg = db.load_config().unwrap();
    app_cfg.custom_notify.enabled = true;
    app_cfg.custom_notify.url = format!("http://{}/notify-fail", addr);
    db.save_config(&app_cfg).await.unwrap();

    let downstream_url = format!("http://{}/downstream", addr);
    let build_wf = |id: &str, policy: WorkflowErrorPolicy| {
        let mut nt_node = mk_node(
            "nt",
            "notify_message",
            "Notify",
            json!({"title": "WF Alert", "body": "Done"}),
        );
        nt_node.on_error = policy;
        WorkflowDefinition {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node("trig", "trigger_manual", "Manual", json!({})),
                nt_node,
                mk_node(
                    "down",
                    "http_request",
                    "Downstream",
                    json!({"url": downstream_url, "method": "POST"}),
                ),
            ],
            edges: vec![
                mk_edge("e1", "trig", "out", "nt"),
                mk_edge("e2", "nt", "out", "down"),
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        }
    };

    let wf_stop = build_wf("wf_nt_stop", WorkflowErrorPolicy::Stop);
    db.upsert_workflow(&wf_stop).await.unwrap();
    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_stop.status, "partial");
    let nt_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "nt")
        .unwrap();
    assert_eq!(nt_stop.status, "failed");
    assert!(nt_stop
        .error
        .as_deref()
        .unwrap_or("")
        .contains("自定义通知发送失败"));
    let down_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_stop.status, "skipped");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 0);

    let wf_cont = build_wf("wf_nt_continue", WorkflowErrorPolicy::Continue);
    db.upsert_workflow(&wf_cont).await.unwrap();
    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    let down_cont = rec_cont
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_cont.status, "success");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 1);

    let wf_only_nt = WorkflowDefinition {
        id: "wf_nt_only".into(),
        name: "Only Notify".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node(
            "nt",
            "notify_message",
            "Notify",
            json!({"title": "WF Alert", "body": "Done"}),
        )],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only_nt).await.unwrap();
    let rec_failed = execute_workflow(&coord, &wf_only_nt, "Manual", vec!["nt".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_failed.status, "failed");

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_concurrent_shutdown_drain_cancels_long_delay() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("shutdown_drain_race.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let wf = WorkflowDefinition {
        id: "wf_shutdown_long_delay".into(),
        name: "ShutdownLongDelay".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("wait", "delay", "HourDelay", json!({"seconds": 3600})),
            mk_node("after", "delay", "AfterDelay", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "wait"),
            mk_edge("e2", "wait", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Race workflow startup directly against shutdown broadcast and drain.
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let barrier_run = Arc::clone(&barrier);
    let wf_handle = tokio::spawn(async move {
        barrier_run.wait().await;
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    barrier.wait().await;
    let t_shutdown = Instant::now();
    shutdown_tx.send(true).unwrap();
    let drained = coord.shutdown_drain(Duration::from_secs(1)).await;
    let wf_res = tokio::time::timeout(Duration::from_secs(1), wf_handle)
        .await
        .expect("workflow racing with shutdown_drain must finish within 1 second")
        .unwrap();

    assert!(drained, "shutdown_drain must complete within 1 second");
    assert!(t_shutdown.elapsed() < Duration::from_secs(1));
    match wf_res {
        Ok(rec) => assert_eq!(rec.status, "cancelled"),
        Err(err) => assert!(
            err.to_string().contains("服务正在关闭"),
            "unexpected error during shutdown race: {}",
            err
        ),
    }
    assert!(!coord.has_active_work());
    assert!(coord.try_mark_workflow_running(&wf.id));
    coord.unmark_workflow_running(&wf.id);

    // Starting a workflow after shutdown must be rejected atomically without registering a job.
    let post_shutdown_err = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .expect_err("workflow must be rejected after shutdown");
    assert!(post_shutdown_err.to_string().contains("服务正在关闭"));
    assert!(!coord.has_active_work());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_finalize_run_record_logs_sqlite_write_failure_and_downgrades_success() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("finalize_write_fail.db");
    let db = Database::open(&db_path).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_sqlite_fail".into(),
        name: "FinalizeWriteFail".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("ok", "delay", "QuickDelay", json!({"seconds": 0})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "ok")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Inject a deterministic SQLite write failure on workflow_runs inserts.
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute_batch(
            "CREATE TRIGGER fail_workflow_runs_insert
             BEFORE INSERT ON workflow_runs
             BEGIN
                 SELECT RAISE(ABORT, 'injected sqlite write failure');
             END;",
        )
        .unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec.status, "success");

    let logs = coord.get_buffered_logs();
    let persist_err_log = logs.iter().find(|ev| {
        ev.level == "ERROR"
            && ev.scope == "Workflow"
            && ev.message.contains(&wf.name)
            && ev.message.contains(&rec.id)
            && ev.message.contains("injected sqlite write failure")
    });
    assert!(
        persist_err_log.is_some(),
        "expected ERROR log naming workflow, run_id, and SQLite error; got: {:?}",
        logs
    );
    assert!(
        !logs
            .iter()
            .any(|ev| ev.level == "SUCCESS" && ev.message.contains(&wf.name)),
        "must not emit SUCCESS completion log when persistence failed; got: {:?}",
        logs
    );
    assert!(
        logs.iter().any(|ev| {
            ev.level == "WARN"
                && ev.scope == "Workflow"
                && ev.message.contains(&wf.name)
                && ev.message.contains("执行结束")
        }),
        "expected downgraded WARN completion log; got: {:?}",
        logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dispatchers_silence_duplicate_skips_and_log_invalid_dag() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dispatch_dag_faults.db")).unwrap();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx.clone());

    let valid_wf = WorkflowDefinition {
        id: "wf_dup_skip".into(),
        name: "DuplicateSkipWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "ev",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("cr", "trigger_cron", "Cron", json!({ "cron": "* * * * *" })),
        ],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&valid_wf).await.unwrap();

    // Reserve the workflow run lock so both dispatchers encounter an expected duplicate-run skip.
    let run_guard = coord
        .try_reserve_workflow_run(&valid_wf.id)
        .expect("workflow run guard should be available");
    coord.clear_buffered_logs();

    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        None,
        json!({ "source": "dup_test" }),
    );
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);

    let mut fired_minutes = HashMap::new();
    let mut cron_tasks = tokio::task::JoinSet::new();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}

    let dup_logs = coord.get_buffered_logs();
    assert!(
        !dup_logs.iter().any(|ev| ev.level == "ERROR"),
        "duplicate-run skips must remain quiet; got: {:?}",
        dup_logs
    );
    drop(run_guard);

    // Replace with a cyclic DAG so both dispatchers encounter an unexpected validation failure.
    db.delete_workflow(&valid_wf.id).await.unwrap();
    let cyclic_wf = WorkflowDefinition {
        id: "wf_cyclic_dispatch".into(),
        name: "CyclicDispatchWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "ev",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("cr", "trigger_cron", "Cron", json!({ "cron": "* * * * *" })),
        ],
        edges: vec![
            mk_edge("e1", "ev", "out", "cr"),
            mk_edge("e2", "cr", "out", "ev"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&cyclic_wf).await.unwrap();

    coord.clear_buffered_logs();
    dispatch_internal_event(coord.clone(), "task_completed", None, None, json!({}));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);
    let event_dag_logs = coord.get_buffered_logs();
    assert!(
        event_dag_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("CyclicDispatchWF")
                && ev.message.contains("循环连线")
        }),
        "expected event dispatcher ERROR log for cyclic DAG; got: {:?}",
        event_dag_logs
    );

    coord.clear_buffered_logs();
    fired_minutes.clear();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}
    let cron_dag_logs = coord.get_buffered_logs();
    assert!(
        cron_dag_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("CyclicDispatchWF")
                && ev.message.contains("循环连线")
        }),
        "expected cron dispatcher ERROR log for cyclic DAG; got: {:?}",
        cron_dag_logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dispatchers_log_sqlite_read_failures() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("dispatch_db_read_fault.db");
    let db = Database::open(&db_path).unwrap();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx.clone());

    // Drop the workflows table to inject a SQLite read failure into list_workflows().
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn.execute_batch("DROP TABLE workflows;").unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    dispatch_internal_event(coord.clone(), "task_completed", None, None, json!({}));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);
    let event_db_logs = coord.get_buffered_logs();
    assert!(
        event_db_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("加载工作流列表失败")
        }),
        "expected event dispatcher ERROR log for SQLite read failure; got: {:?}",
        event_db_logs
    );

    coord.clear_buffered_logs();
    let mut fired_minutes = HashMap::new();
    let mut cron_tasks = tokio::task::JoinSet::new();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}
    let cron_db_logs = coord.get_buffered_logs();
    assert!(
        cron_db_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("定时调度加载工作流列表失败")
        }),
        "expected cron dispatcher ERROR log for SQLite read failure; got: {:?}",
        cron_db_logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_checkpointing_and_startup_recovery_preserves_node_runs() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_crash_recovery.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_crash_recovery".into(),
        name: "Crash Recovery WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("slow", "delay", "LongDelay", json!({"seconds": 60})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "slow")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    // Wait until the trigger node finishes and is checkpointed to SQLite while the delay node is still running.
    let checkpointed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let runs = db.list_workflow_runs(&wf.id, 5).await.unwrap();
            if let Some(run) = runs.first() {
                if run.status == "running"
                    && run
                        .node_runs
                        .iter()
                        .any(|nr| nr.node_id == "trig" && nr.status == "success")
                {
                    return run.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("expected running checkpoint with completed trigger node before crash");

    // Simulate an abrupt process kill by aborting the executor task.
    handle.abort();
    let _ = handle.await;

    let before_recovery = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(before_recovery.len(), 1);
    assert_eq!(before_recovery[0].id, checkpointed.id);
    assert_eq!(before_recovery[0].status, "running");
    assert!(before_recovery[0]
        .node_runs
        .iter()
        .any(|nr| nr.node_id == "trig" && nr.status == "success"));

    let report = db.recover_interrupted_workflow_runs().await.unwrap();
    assert_eq!(report.interrupted_runs, 1);
    assert_eq!(report.updated_workflows, 1);

    let after_recovery = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(after_recovery.len(), 1);
    assert_eq!(after_recovery[0].id, checkpointed.id);
    assert_eq!(after_recovery[0].status, "interrupted");
    assert!(after_recovery[0]
        .node_runs
        .iter()
        .any(|nr| nr.node_id == "trig" && nr.status == "success"));

    let saved_wf = db.get_workflow(&wf.id).await.unwrap().unwrap();
    assert!(saved_wf.last_run_at.is_some());
    assert!(
        saved_wf.last_status.starts_with("interrupted:"),
        "expected interrupted parent last_status, got: {}",
        saved_wf.last_status
    );

    // Repeating startup recovery must be idempotent.
    let second_report = db.recover_interrupted_workflow_runs().await.unwrap();
    assert_eq!(second_report.interrupted_runs, 0);
    assert_eq!(second_report.updated_workflows, 0);

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_finalize_workflow_run_rolls_back_atomically_on_workflow_update_failure() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("finalize_atomic_rollback.db");
    let db = Database::open(&db_path).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_atomic_rollback".into(),
        name: "AtomicRollbackWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("ok", "delay", "QuickDelay", json!({"seconds": 0})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "ok")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Fail the parent workflow UPDATE inside finalize_workflow_run while allowing workflow_runs writes.
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute_batch(
            "CREATE TRIGGER fail_workflows_update
             BEFORE UPDATE ON workflows
             BEGIN
                 SELECT RAISE(ABORT, 'injected workflows update failure');
             END;",
        )
        .unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec.status, "success");

    let logs = coord.get_buffered_logs();
    assert!(
        logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains(&rec.id)
                && ev.message.contains("injected workflows update failure")
        }),
        "expected ERROR log on atomic finalization rollback; got: {:?}",
        logs
    );

    // Because finalize_workflow_run ran in one immediate transaction, the run row must remain at its prior checkpointed status rather than committing success without updating workflows.
    let runs = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "running");

    coord.shutdown_log_writer().await;
}
