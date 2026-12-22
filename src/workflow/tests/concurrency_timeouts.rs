use super::super::executor::execute_workflow_with_node_concurrency;
use super::super::{dispatch_internal_event, execute_workflow, tick_cron_workflows};
use super::*;
use crate::models::{WorkflowDefinition, WorkflowErrorPolicy};
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_per_node_timeout_respects_error_policy() {
    let (tmp_dir, db, coord) = make_test_coord("node_timeout");

    // Stop policy skips downstream after timeout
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

    // Continue policy allows downstream to run after timeout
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

    // Burst via dispatch_internal_event across 5 matching workflows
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

    // Burst via tick_cron_workflows across 5 matching workflows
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
