use super::execute_workflow;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode};
use chrono::Utc;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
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
    let tmp_dir = std::env::temp_dir().join(format!("strmflow_wf_test_{}", Uuid::new_v4().simple()));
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
    db.upsert_workflow(&wf).unwrap();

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

async fn spawn_502_server(hits: Arc<AtomicUsize>) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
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
    db.upsert_workflow(&wf).unwrap();

    // 1. Strict policy rejects loopback before connecting
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    let req_run1 = rec.node_runs.iter().find(|r| r.node_id == "req").unwrap();
    assert_eq!(req_run1.status, "failed");
    assert!(req_run1.error.as_deref().unwrap_or("").contains("disallowed"));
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
