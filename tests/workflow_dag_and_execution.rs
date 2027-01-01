mod common;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Router,
};
use chrono::{Local, TimeZone, Timelike, Utc};
use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use strmflow::engine::SyncCoordinator;
use strmflow::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun,
    WorkflowRunRecord,
};
use strmflow::workflow::{
    cron_matches_local, dispatch_internal_event, execute_workflow, tick_cron_workflows,
    tick_cron_workflows_with_loaded, validate_cron_expr, validate_workflow_dag,
};
use tokio::sync::Notify;

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, Clone)]
struct CapturedHttpCall {
    headers: HashMap<String, String>,
    body: String,
}

#[derive(Clone)]
struct StubHttpState {
    captured: Arc<Mutex<Vec<CapturedHttpCall>>>,
    gate_entered: Arc<Notify>,
    gate_release: Arc<Notify>,
}

struct StubHttpServer {
    base_url: String,
    state: StubHttpState,
    _guard: AbortOnDrop,
}

impl StubHttpServer {
    async fn start() -> Self {
        let state = StubHttpState {
            captured: Arc::new(Mutex::new(Vec::new())),
            gate_entered: Arc::new(Notify::new()),
            gate_release: Arc::new(Notify::new()),
        };
        let app = Router::new()
            .route(
                "/capture",
                post(
                    |State(state): State<StubHttpState>, headers: HeaderMap, body: String| async move {
                        let hdr_map = headers
                            .iter()
                            .filter_map(|(k, v)| {
                                v.to_str()
                                    .ok()
                                    .map(|vs| (k.as_str().to_lowercase(), vs.to_string()))
                            })
                            .collect();
                        state.captured.lock().push(CapturedHttpCall {
                            headers: hdr_map,
                            body,
                        });
                        (StatusCode::OK, "captured")
                    },
                ),
            )
            .route(
                "/gate",
                get(|State(state): State<StubHttpState>| async move {
                    state.gate_entered.notify_one();
                    state.gate_release.notified().await;
                    (StatusCode::OK, "gate-released")
                }),
            )
            .route(
                "/fail-502",
                post(|| async { (StatusCode::BAD_GATEWAY, "upstream unavailable") })
                    .get(|| async { (StatusCode::BAD_GATEWAY, "upstream unavailable") }),
            )
            .route("/ok", get(|| async { (StatusCode::OK, "ok") }))
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind stub HTTP server");
        let addr = listener.local_addr().expect("stub local addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url: format!("http://{}", addr),
            state,
            _guard: AbortOnDrop(handle),
        }
    }

    fn capture_url(&self) -> String {
        format!("{}/capture", self.base_url)
    }

    fn gate_url(&self) -> String {
        format!("{}/gate", self.base_url)
    }

    fn fail_502_url(&self) -> String {
        format!("{}/fail-502", self.base_url)
    }

    fn calls(&self) -> Vec<CapturedHttpCall> {
        self.state.captured.lock().clone()
    }

    async fn wait_for_gate_entry(&self) {
        self.state.gate_entered.notified().await;
    }

    fn release_gate(&self) {
        self.state.gate_release.notify_one();
    }
}

async fn wait_for_workflow_job_phase<F>(
    coord: &SyncCoordinator,
    target_id: &str,
    phase_matches: F,
    description: &str,
) -> String
where
    F: Fn(&str) -> bool,
{
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(job) = coord.list_active_jobs().into_iter().find(|j| {
                j.kind == "workflow" && j.target_id == target_id && phase_matches(&j.phase)
            }) {
                return job.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for workflow job ({})", description))
}

fn make_node(id: &str, kind: &str, config: Value, on_error: WorkflowErrorPolicy) -> WorkflowNode {
    WorkflowNode {
        id: id.to_string(),
        kind: kind.to_string(),
        label: format!("Node-{}", id),
        x: 0.0,
        y: 0.0,
        config,
        on_error,
    }
}

fn make_edge(id: &str, source: &str, source_port: &str, target: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: id.to_string(),
        source: source.to_string(),
        source_port: source_port.to_string(),
        target: target.to_string(),
    }
}

fn make_workflow(
    id: &str,
    name: &str,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> WorkflowDefinition {
    WorkflowDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes,
        edges,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    }
}

fn find_node<'a>(record: &'a WorkflowRunRecord, node_id: &str) -> &'a WorkflowNodeRun {
    record
        .node_runs
        .iter()
        .find(|r| r.node_id == node_id)
        .unwrap_or_else(|| panic!("expected node run for '{}'", node_id))
}

fn run_pos(record: &WorkflowRunRecord, node_id: &str) -> usize {
    record
        .node_runs
        .iter()
        .position(|r| r.node_id == node_id)
        .unwrap_or_else(|| panic!("expected node '{}' in node_runs", node_id))
}

#[test]
fn test_dag_validation_accepts_empty_multi_root_and_complex_acyclic_graphs() {
    let empty_wf = make_workflow("wf_empty", "Empty", vec![], vec![]);
    assert!(validate_workflow_dag(&empty_wf).is_ok());

    let single_node = make_workflow(
        "wf_single",
        "Single",
        vec![make_node(
            "root",
            "trigger_manual",
            json!({}),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    assert!(validate_workflow_dag(&single_node).is_ok());

    // Disconnected multi-component DAG with multiple trigger types and parallel edges.
    let multi_component = make_workflow(
        "wf_multi",
        "MultiComponent",
        vec![
            make_node("t1", "trigger_manual", json!({}), WorkflowErrorPolicy::Stop),
            make_node(
                "t2",
                "trigger_webhook",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "t3",
                "trigger_event",
                json!({ "event_type": "task_completed" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c1",
                "condition",
                json!({ "rule": "always_true" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "d1",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "d2",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("m1", "merge", json!({}), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "t1", "out", "c1"),
            make_edge("e2", "c1", "true", "d1"),
            make_edge("e3", "c1", "false", "d1"),
            make_edge("e4", "t2", "out", "d2"),
            make_edge("e5", "d1", "out", "m1"),
            make_edge("e6", "d2", "out", "m1"),
        ],
    );
    assert!(validate_workflow_dag(&multi_component).is_ok());

    // Empty or missing cron expression on trigger_cron is allowed during DAG validation.
    let cron_variants = make_workflow(
        "wf_cron_ok",
        "CronVariants",
        vec![
            make_node(
                "c_valid",
                "trigger_cron",
                json!({ "cron": "0,30 8-18/2 1,15 1-12 1-5" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_blank",
                "trigger_cron",
                json!({ "cron": "   " }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_missing",
                "trigger_cron",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![],
    );
    assert!(validate_workflow_dag(&cron_variants).is_ok());
}

#[tokio::test]
async fn test_dag_validation_rejects_cycles_missing_refs_and_malformed_nodes() {
    let delay0 = || json!({ "seconds": 0 });

    // Self-loop.
    let self_loop = make_workflow(
        "wf_self",
        "SelfLoop",
        vec![make_node("a", "delay", delay0(), WorkflowErrorPolicy::Stop)],
        vec![make_edge("e1", "a", "out", "a")],
    );
    assert!(validate_workflow_dag(&self_loop).is_err());

    // Acyclic prefix leading into a 3-node cycle (Kahn's algorithm visits root only).
    let prefix_into_cycle = make_workflow(
        "wf_prefix_cycle",
        "PrefixCycle",
        vec![
            make_node(
                "root",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("a", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("b", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("c", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e0", "root", "out", "a"),
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "b", "out", "c"),
            make_edge("e3", "c", "out", "a"),
        ],
    );
    assert!(validate_workflow_dag(&prefix_into_cycle).is_err());

    // Disconnected acyclic component alongside a cyclic component.
    let mixed_cycle = make_workflow(
        "wf_mixed_cycle",
        "MixedCycle",
        vec![
            make_node("ok1", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("ok2", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("x", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("y", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e_ok", "ok1", "out", "ok2"),
            make_edge("e_xy", "x", "out", "y"),
            make_edge("e_yx", "y", "out", "x"),
        ],
    );
    assert!(validate_workflow_dag(&mixed_cycle).is_err());

    // Missing source, missing target, and both missing.
    let missing_source = make_workflow(
        "wf_msrc",
        "MissingSrc",
        vec![make_node("b", "delay", delay0(), WorkflowErrorPolicy::Stop)],
        vec![make_edge("e1", "ghost", "out", "b")],
    );
    assert!(validate_workflow_dag(&missing_source).is_err());

    let missing_target = make_workflow(
        "wf_mdst",
        "MissingDst",
        vec![make_node("a", "delay", delay0(), WorkflowErrorPolicy::Stop)],
        vec![make_edge("e1", "a", "out", "ghost")],
    );
    assert!(validate_workflow_dag(&missing_target).is_err());

    let missing_both = make_workflow(
        "wf_mboth",
        "MissingBoth",
        vec![make_node("a", "delay", delay0(), WorkflowErrorPolicy::Stop)],
        vec![make_edge("e1", "ghost1", "out", "ghost2")],
    );
    assert!(validate_workflow_dag(&missing_both).is_err());

    // Empty, whitespace-only, and duplicate node IDs.
    let empty_id = make_workflow(
        "wf_empty_id",
        "EmptyId",
        vec![make_node("", "delay", delay0(), WorkflowErrorPolicy::Stop)],
        vec![],
    );
    assert!(validate_workflow_dag(&empty_id).is_err());

    let ws_id = make_workflow(
        "wf_ws_id",
        "WsId",
        vec![make_node(
            " \t\n ",
            "delay",
            delay0(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    assert!(validate_workflow_dag(&ws_id).is_err());

    let dup_id = make_workflow(
        "wf_dup_id",
        "DupId",
        vec![
            make_node("dup", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("dup", "merge", json!({}), WorkflowErrorPolicy::Stop),
        ],
        vec![],
    );
    assert!(validate_workflow_dag(&dup_id).is_err());

    // Invalid cron expression on trigger_cron is rejected.
    for bad_cron in ["99 * * * *", "*/0 * * * *", "* * * *", "10-5 * * * *"] {
        let bad_wf = make_workflow(
            "wf_bad_cron",
            "BadCron",
            vec![make_node(
                "c1",
                "trigger_cron",
                json!({ "cron": bad_cron }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        assert!(
            validate_workflow_dag(&bad_wf).is_err(),
            "expected invalid cron '{}' to fail DAG validation",
            bad_cron
        );
    }

    // execute_workflow must reject invalid DAGs before locking or persisting runs.
    let h = TestHarness::new().await;
    h.db.upsert_workflow(&prefix_into_cycle).await.unwrap();
    let err = execute_workflow(&h.coord, &prefix_into_cycle, "Manual", vec![], json!({}))
        .await
        .expect_err("cyclic workflow must fail execution pre-flight validation");
    assert!(err.to_string().contains("循环"));
    assert!(
        h.coord.try_mark_workflow_running(&prefix_into_cycle.id),
        "failed DAG validation must not leave workflow marked running"
    );
    h.coord.unmark_workflow_running(&prefix_into_cycle.id);
    let runs =
        h.db.list_workflow_runs(&prefix_into_cycle.id, 10)
            .await
            .unwrap();
    assert!(
        runs.is_empty(),
        "invalid DAG must not persist a workflow run record"
    );
}

#[tokio::test]
async fn test_entry_node_resolution_precedence_and_reachability() {
    let h = TestHarness::new().await;
    let delay0 = || json!({ "seconds": 0 });

    // Workflow with manual trigger, cron trigger, and webhook trigger on separate branches.
    let wf = make_workflow(
        "wf_entry_prec",
        "EntryPrecedence",
        vec![
            make_node(
                "t_manual",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "t_cron",
                "trigger_cron",
                json!({ "cron": "0 3 * * *" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "t_hook",
                "trigger_webhook",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("m_step", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("c_step", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("h_step", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node(
                "shared_merge",
                "merge",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "t_manual", "out", "m_step"),
            make_edge("e2", "t_cron", "out", "c_step"),
            make_edge("e3", "t_hook", "out", "h_step"),
            make_edge("e4", "c_step", "out", "shared_merge"),
            make_edge("e5", "h_step", "out", "shared_merge"),
        ],
    );

    // Explicit entry_node_ids takes precedence over trigger_manual.
    let explicit_rec = execute_workflow(
        &h.coord,
        &wf,
        "Webhook",
        vec!["t_hook".to_string()],
        json!({}),
    )
    .await
    .unwrap();
    assert_eq!(explicit_rec.status, "success");
    assert_eq!(find_node(&explicit_rec, "t_hook").status, "success");
    assert_eq!(find_node(&explicit_rec, "h_step").status, "success");
    assert_eq!(find_node(&explicit_rec, "shared_merge").status, "success");
    assert_eq!(find_node(&explicit_rec, "t_manual").status, "skipped");
    assert_eq!(
        find_node(&explicit_rec, "t_manual").summary,
        "不在本次触发分支路径上"
    );
    assert_eq!(find_node(&explicit_rec, "m_step").status, "skipped");
    assert_eq!(find_node(&explicit_rec, "t_cron").status, "skipped");
    assert_eq!(find_node(&explicit_rec, "c_step").status, "skipped");

    // Multi-entry explicit run executes both selected branches and converges at merge.
    let multi_rec = execute_workflow(
        &h.coord,
        &wf,
        "MultiEntry",
        vec![
            "t_cron".to_string(),
            "t_hook".to_string(),
            "nonexistent".to_string(),
        ],
        json!({}),
    )
    .await
    .unwrap();
    assert_eq!(multi_rec.status, "success");
    assert_eq!(find_node(&multi_rec, "t_cron").status, "success");
    assert_eq!(find_node(&multi_rec, "c_step").status, "success");
    assert_eq!(find_node(&multi_rec, "t_hook").status, "success");
    assert_eq!(find_node(&multi_rec, "h_step").status, "success");
    assert_eq!(find_node(&multi_rec, "shared_merge").status, "success");
    assert_eq!(find_node(&multi_rec, "t_manual").status, "skipped");
    assert!(run_pos(&multi_rec, "c_step") < run_pos(&multi_rec, "shared_merge"));
    assert!(run_pos(&multi_rec, "h_step") < run_pos(&multi_rec, "shared_merge"));

    // Empty or all-unknown explicit entry_node_ids falls back to trigger_manual.
    for entries in [vec![], vec!["ghost_entry".to_string()]] {
        let manual_rec = execute_workflow(&h.coord, &wf, "Manual", entries, json!({}))
            .await
            .unwrap();
        assert_eq!(manual_rec.status, "success");
        assert_eq!(find_node(&manual_rec, "t_manual").status, "success");
        assert_eq!(find_node(&manual_rec, "m_step").status, "success");
        assert_eq!(find_node(&manual_rec, "t_cron").status, "skipped");
        assert_eq!(find_node(&manual_rec, "t_hook").status, "skipped");
        assert_eq!(find_node(&manual_rec, "shared_merge").status, "skipped");
    }

    // Without trigger_manual nodes, empty entry_node_ids falls back to all zero-in-degree roots.
    let root_fallback_wf = make_workflow(
        "wf_root_fallback",
        "RootFallback",
        vec![
            make_node("r1", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("r2", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("sink", "merge", json!({}), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "r1", "out", "sink"),
            make_edge("e2", "r2", "out", "sink"),
        ],
    );
    let root_rec = execute_workflow(&h.coord, &root_fallback_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(root_rec.status, "success");
    assert_eq!(find_node(&root_rec, "r1").status, "success");
    assert_eq!(find_node(&root_rec, "r2").status, "success");
    assert_eq!(find_node(&root_rec, "sink").status, "success");
    assert!(run_pos(&root_rec, "r1") < run_pos(&root_rec, "sink"));
    assert!(run_pos(&root_rec, "r2") < run_pos(&root_rec, "sink"));
}

#[tokio::test]
async fn test_template_variable_resolution_with_upstream_metrics_and_headers() {
    let h = TestHarness::new().await;
    let stub = StubHttpServer::start().await;

    // Seed drive + task with two video files so task_sync emits real STRM counts.
    h.seed_account("acc_tpl").await;
    h.seed_drive("drv_tpl", "acc_tpl", "").await;
    h.seed_task("task_tpl", "drv_tpl", "/Movies").await;
    h.mock.set_default_start_page_token("tok_tpl_1");
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_movies", "drv_tpl", "Movies"),
            drive_video_json("vid_1", "fld_movies", "Alpha.mkv", 2_000_000),
            drive_video_json("vid_2", "fld_movies", "Beta.mp4", 3_000_000)
        ]
    })));

    let wf = make_workflow(
        "wf_tpl_metrics",
        "MediaSync-Pipeline",
        vec![
            make_node(
                "trig",
                "trigger_webhook",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "pull",
                "drive_pull_tree",
                json!({ "drive_id": "drv_tpl" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "sync",
                "task_sync",
                json!({ "task_id": "task_tpl", "mode": "full_tree", "dry_run": false }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "pause_zero",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("mrg", "merge", json!({}), WorkflowErrorPolicy::Stop),
            make_node(
                "hook",
                "http_request",
                json!({
                    "method": "POST",
                    "url": stub.capture_url(),
                    "headers": {
                        "X-Workflow-Test": "strmflow-it",
                        "Content-Type": "text/plain"
                    },
                    "body": "wf={{workflow_name}}|src={{trigger_source}}|c={{strm_created}}|d={{strm_deleted}}|ch={{changed_count}}|dup={{dedupe_found}}|pl={{payload}}|sum={{summary}}|keep={{unknown_token}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "note",
                "notify_message",
                json!({
                    "title": "[{{trigger_source}}] {{workflow_name}} +{{strm_created}}",
                    "body": "Changed={{changed_count}} Summary={{summary}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "pull"),
            make_edge("e2", "pull", "out", "sync"),
            make_edge("e3", "pull", "out", "pause_zero"),
            make_edge("e4", "sync", "out", "mrg"),
            make_edge("e5", "pause_zero", "out", "mrg"),
            make_edge("e6", "mrg", "out", "hook"),
            make_edge("e7", "hook", "out", "note"),
        ],
    );

    let rec = execute_workflow(
        &h.coord,
        &wf,
        "WebhookAPI",
        vec!["trig".to_string()],
        json!({ "library": "Movies", "priority": 1 }),
    )
    .await
    .unwrap();

    assert_eq!(rec.status, "success");
    let sync_run = find_node(&rec, "sync");
    assert_eq!(sync_run.strm_created, 2);
    assert_eq!(sync_run.changed_count, 2);

    let mrg_run = find_node(&rec, "mrg");
    assert_eq!(mrg_run.strm_created, 2);
    assert_eq!(mrg_run.changed_count, 2);

    let calls = stub.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].headers.get("x-workflow-test").map(String::as_str),
        Some("strmflow-it")
    );
    let body = &calls[0].body;
    assert!(body.contains("wf=MediaSync-Pipeline"));
    assert!(body.contains("src=WebhookAPI"));
    assert!(body.contains("c=2|d=0|ch=2|dup=0"));
    assert!(body.contains("pl={\"library\":\"Movies\",\"priority\":1}"));
    assert!(body.contains("sum=Node-mrg: 汇合完成：累计 +2 / -0 STRM，变更 2"));
    assert!(body.contains("keep={{unknown_token}}"));

    let note_run = find_node(&rec, "note");
    assert!(
        note_run.summary.contains("[WebhookAPI] MediaSync-Pipeline"),
        "unexpected notify summary: {}",
        note_run.summary
    );

    // Null payload and trigger-only upstream fall back to empty payload and default summary.
    let wf_null = make_workflow(
        "wf_tpl_null_edge",
        "NullEdge",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "hook",
                "http_request",
                json!({
                    "method": "POST",
                    "url": stub.capture_url(),
                    "body": "sum={{summary}}|pl={{payload}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![make_edge("e1", "trig", "out", "hook")],
    );
    let null_rec = execute_workflow(&h.coord, &wf_null, "Manual", vec![], Value::Null)
        .await
        .unwrap();
    assert_eq!(null_rec.status, "success");
    let calls_after = stub.calls();
    assert_eq!(calls_after.len(), 2);
    assert_eq!(calls_after[1].body, "sum=上游已完成|pl=");
}

#[tokio::test]
async fn test_condition_branching_all_rules_ports_and_diamond_reconvergence() {
    let h = TestHarness::new().await;
    let delay0 = || json!({ "seconds": 0 });

    // Diamond reconvergence: condition routes to `true_path`, skips `false_path`,
    // `always_out` uses port `"out"` (always active), and `rejoin` merges both branches.
    let diamond_cond_wf = make_workflow(
        "wf_cond_diamond",
        "CondDiamond",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "cond",
                "condition",
                json!({ "rule": "payload_contains", "keyword": "HDR10" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("true_path", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("false_path", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("always_out", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("rejoin", "merge", json!({}), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "trig", "out", "cond"),
            make_edge("e2", "cond", "true", "true_path"),
            make_edge("e3", "cond", "false", "false_path"),
            make_edge("e4", "cond", "out", "always_out"),
            make_edge("e5", "true_path", "out", "rejoin"),
            make_edge("e6", "false_path", "out", "rejoin"),
        ],
    );

    let hit_rec = execute_workflow(
        &h.coord,
        &diamond_cond_wf,
        "Webhook",
        vec!["trig".to_string()],
        json!({ "codec": "hevc_hdr10_main" }),
    )
    .await
    .unwrap();
    assert_eq!(hit_rec.status, "success");
    assert_eq!(
        find_node(&hit_rec, "cond").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(find_node(&hit_rec, "true_path").status, "success");
    assert_eq!(find_node(&hit_rec, "false_path").status, "skipped");
    assert_eq!(find_node(&hit_rec, "always_out").status, "success");
    assert_eq!(find_node(&hit_rec, "rejoin").status, "success");

    // Whitespace-only keyword in payload_contains evaluates to false; `out` port still runs.
    let ws_cond_wf = make_workflow(
        "wf_cond_ws",
        "CondWs",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "cond",
                "condition",
                json!({ "rule": "payload_contains", "keyword": "   " }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("t_branch", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("f_branch", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("o_branch", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "trig", "out", "cond"),
            make_edge("e2", "cond", "true", "t_branch"),
            make_edge("e3", "cond", "false", "f_branch"),
            make_edge("e4", "cond", "out", "o_branch"),
        ],
    );
    let ws_rec = execute_workflow(
        &h.coord,
        &ws_cond_wf,
        "Manual",
        vec![],
        json!({ "text": "anything" }),
    )
    .await
    .unwrap();
    assert_eq!(
        find_node(&ws_rec, "cond").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(find_node(&ws_rec, "t_branch").status, "skipped");
    assert_eq!(find_node(&ws_rec, "f_branch").status, "success");
    assert_eq!(find_node(&ws_rec, "o_branch").status, "success");

    // Seed real task_sync producing 1 STRM to test numeric condition rules end-to-end.
    h.seed_account("acc_cond").await;
    h.seed_drive("drv_cond", "acc_cond", "").await;
    h.seed_task("task_cond", "drv_cond", "/Shows").await;
    h.mock.set_default_start_page_token("tok_cond_1");
    h.mock.push_files(MockResponse::ok(json!({
        "files": [
            drive_folder_json("fld_shows", "drv_cond", "Shows"),
            drive_video_json("vid_ep1", "fld_shows", "Episode01.mkv", 1_500_000)
        ]
    })));

    let rules_wf = make_workflow(
        "wf_cond_rules",
        "CondRules",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "pull",
                "drive_pull_tree",
                json!({ "drive_id": "drv_cond" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "sync",
                "task_sync",
                json!({ "task_id": "task_cond", "mode": "full_tree", "dry_run": false }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_changes",
                "condition",
                json!({ "rule": "prev_has_changes" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_gte_hit",
                "condition",
                json!({ "rule": "prev_strm_created_gte", "threshold": 1 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_gte_miss",
                "condition",
                json!({ "rule": "prev_strm_created_gte", "threshold": 2 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_dedupe_miss",
                "condition",
                json!({ "rule": "prev_dedupe_found", "threshold": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_err_ok",
                "condition",
                json!({ "rule": "prev_errors_empty" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_always_t",
                "condition",
                json!({ "rule": "always_true" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_always_f",
                "condition",
                json!({ "rule": "always_false" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_unknown",
                "condition",
                json!({ "rule": "nonexistent_rule" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e0", "trig", "out", "pull"),
            make_edge("e1", "pull", "out", "sync"),
            make_edge("e2", "sync", "out", "c_changes"),
            make_edge("e3", "sync", "out", "c_gte_hit"),
            make_edge("e4", "sync", "out", "c_gte_miss"),
            make_edge("e5", "sync", "out", "c_dedupe_miss"),
            make_edge("e6", "sync", "out", "c_err_ok"),
            make_edge("e7", "sync", "out", "c_always_t"),
            make_edge("e8", "sync", "out", "c_always_f"),
            make_edge("e9", "sync", "out", "c_unknown"),
        ],
    );

    let rules_rec = execute_workflow(&h.coord, &rules_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(rules_rec.status, "success");
    assert_eq!(
        find_node(&rules_rec, "c_changes").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(
        find_node(&rules_rec, "c_gte_hit").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(
        find_node(&rules_rec, "c_gte_miss").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(
        find_node(&rules_rec, "c_dedupe_miss")
            .branch_taken
            .as_deref(),
        Some("false")
    );
    assert_eq!(
        find_node(&rules_rec, "c_err_ok").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(
        find_node(&rules_rec, "c_always_t").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(
        find_node(&rules_rec, "c_always_f").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(
        find_node(&rules_rec, "c_unknown").branch_taken.as_deref(),
        Some("false")
    );
}

#[tokio::test]
async fn test_execution_lifecycle_persistence_topological_order_and_reentrancy() {
    let h = TestHarness::new().await;
    let delay0 = || json!({ "seconds": 0 });

    let wf = make_workflow(
        "wf_lifecycle",
        "LifecycleDAG",
        vec![
            make_node(
                "start",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("b1", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("b2", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("b1_sub", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("join", "merge", json!({}), WorkflowErrorPolicy::Stop),
            make_node("finish", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "start", "out", "b1"),
            make_edge("e2", "start", "out", "b2"),
            make_edge("e3", "b1", "out", "b1_sub"),
            make_edge("e4", "b1_sub", "out", "join"),
            make_edge("e5", "b2", "out", "join"),
            make_edge("e6", "join", "out", "finish"),
        ],
    );
    h.db.upsert_workflow(&wf).await.unwrap();

    let rec1 = execute_workflow(&h.coord, &wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    let rec2 = execute_workflow(&h.coord, &wf, "CronSchedule", vec![], json!({}))
        .await
        .unwrap();

    assert_eq!(rec1.status, "success");
    assert_eq!(rec2.status, "success");
    assert_ne!(rec1.id, rec2.id);

    // Topological ordering invariants across both runs.
    for rec in [&rec1, &rec2] {
        assert!(run_pos(rec, "start") < run_pos(rec, "b1"));
        assert!(run_pos(rec, "start") < run_pos(rec, "b2"));
        assert!(run_pos(rec, "b1") < run_pos(rec, "b1_sub"));
        assert!(run_pos(rec, "b1_sub") < run_pos(rec, "join"));
        assert!(run_pos(rec, "b2") < run_pos(rec, "join"));
        assert!(run_pos(rec, "join") < run_pos(rec, "finish"));
    }

    // Run history persisted and workflow last_run_at / last_status updated.
    let runs = h.db.list_workflow_runs(&wf.id, 10).await.unwrap();
    assert_eq!(runs.len(), 2);
    let run_ids: Vec<&str> = runs.iter().map(|r| r.id.as_str()).collect();
    assert!(run_ids.contains(&rec1.id.as_str()));
    assert!(run_ids.contains(&rec2.id.as_str()));

    let stored_wf = h.db.get_workflow(&wf.id).await.unwrap().unwrap();
    assert!(stored_wf.last_run_at.is_some());
    assert!(
        stored_wf.last_status.starts_with("success:"),
        "expected last_status prefix 'success:', got: {}",
        stored_wf.last_status
    );

    // Re-entrancy guard blocks overlapping execution and releases on completion.
    assert!(h.coord.try_mark_workflow_running(&wf.id));
    let dup_err = execute_workflow(&h.coord, &wf, "Manual", vec![], json!({}))
        .await
        .expect_err("concurrent execution of same workflow ID must be rejected");
    assert!(dup_err.to_string().contains("正在运行中"));
    h.coord.unmark_workflow_running(&wf.id);

    let rec3 = execute_workflow(&h.coord, &wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(rec3.status, "success");
    assert_eq!(h.db.list_workflow_runs(&wf.id, 10).await.unwrap().len(), 3);
}

#[tokio::test]
async fn test_node_failure_handling_timeout_http_status_and_error_policies() {
    let h = TestHarness::new().await;
    let stub = StubHttpServer::start().await;
    let delay0 = || json!({ "seconds": 0 });

    // Non-2xx HTTP status fails node; Stop policy skips downstream transitively.
    let http_fail_wf = make_workflow(
        "wf_http_502",
        "HttpFailStop",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "bad_http",
                "http_request",
                json!({ "method": "POST", "url": stub.fail_502_url(), "body": "ping" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("down_1", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("down_2", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "trig", "out", "bad_http"),
            make_edge("e2", "bad_http", "out", "down_1"),
            make_edge("e3", "down_1", "out", "down_2"),
        ],
    );
    let http_rec = execute_workflow(&h.coord, &http_fail_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(http_rec.status, "partial");
    let bad_http_run = find_node(&http_rec, "bad_http");
    assert_eq!(bad_http_run.status, "failed");
    assert!(
        bad_http_run.error.as_deref().unwrap_or("").contains("502"),
        "expected HTTP 502 error, got: {:?}",
        bad_http_run.error
    );
    assert_eq!(find_node(&http_rec, "down_1").status, "skipped");
    assert_eq!(find_node(&http_rec, "down_2").status, "skipped");

    // Per-node timeout_secs expires a long delay and marks the node failed with timeout error.
    let timeout_wf = make_workflow(
        "wf_node_timeout",
        "NodeTimeout",
        vec![
            make_node(
                "slow",
                "delay",
                json!({ "seconds": 5.0, "timeout_secs": 0.08 }),
                WorkflowErrorPolicy::Continue,
            ),
            make_node(
                "check_err",
                "condition",
                json!({ "rule": "prev_errors_empty" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![make_edge("e1", "slow", "out", "check_err")],
    );
    let timeout_rec = execute_workflow(&h.coord, &timeout_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(timeout_rec.status, "partial");
    let slow_run = find_node(&timeout_rec, "slow");
    assert_eq!(slow_run.status, "failed");
    assert!(
        slow_run.summary.contains("执行超时"),
        "expected timeout summary, got: {}",
        slow_run.summary
    );
    assert_eq!(
        find_node(&timeout_rec, "check_err").branch_taken.as_deref(),
        Some("false")
    );

    // Missing required node configs and unknown node kinds fail cleanly;
    // when zero nodes succeed, overall status is "failed".
    let all_fail_wf = make_workflow(
        "wf_all_fail_kinds",
        "AllFailKinds",
        vec![
            make_node(
                "f_http",
                "http_request",
                json!({ "url": "" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "f_emby",
                "emby_refresh",
                json!({ "target_path": "" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "f_pull",
                "drive_pull_tree",
                json!({ "drive_id": "" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "f_task",
                "task_sync",
                json!({ "task_id": "" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "f_unknown",
                "unknown_node_type",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![],
    );
    let all_fail_rec = execute_workflow(&h.coord, &all_fail_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(all_fail_rec.status, "failed");
    for id in ["f_http", "f_emby", "f_pull", "f_task", "f_unknown"] {
        let nr = find_node(&all_fail_rec, id);
        assert_eq!(nr.status, "failed", "expected '{}' to fail", id);
        assert!(nr.error.is_some());
    }
}

#[tokio::test]
async fn test_cancellation_and_pause_resume_boundaries() {
    let h = TestHarness::new().await;

    // Cancellation boundary: cancel active workflow job while delay node is sleeping.
    let cancel_wf = make_workflow(
        "wf_cancel_test",
        "CancelBoundary",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "long_wait",
                "delay",
                json!({ "seconds": 10.0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "after_wait",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "long_wait"),
            make_edge("e2", "long_wait", "out", "after_wait"),
        ],
    );
    h.db.upsert_workflow(&cancel_wf).await.unwrap();

    let coord_clone = h.coord.clone();
    let wf_clone = cancel_wf.clone();
    let exec_handle = tokio::spawn(async move {
        execute_workflow(&coord_clone, &wf_clone, "Manual", vec![], json!({})).await
    });

    // Wait until `long_wait` is actively executing before cancelling the workflow job.
    let job_id = wait_for_workflow_job_phase(
        &h.coord,
        "wf_cancel_test",
        |phase| phase.contains("Node-long_wait"),
        "wf_cancel_test entering Node-long_wait",
    )
    .await;
    h.coord
        .cancel_job(&job_id)
        .expect("cancel active workflow job");

    let cancel_rec = tokio::time::timeout(Duration::from_secs(3), exec_handle)
        .await
        .expect("cancelled workflow must terminate promptly")
        .expect("workflow task should not panic")
        .expect("cancelled workflow should return run record");

    assert_eq!(cancel_rec.status, "cancelled");
    assert!(cancel_rec.summary.contains("已取消"));
    assert_eq!(find_node(&cancel_rec, "long_wait").status, "cancelled");
    let after_run = find_node(&cancel_rec, "after_wait");
    assert_eq!(after_run.status, "skipped");
    assert_eq!(after_run.summary, "工作流已取消");

    // Re-entrancy guard must be released after cancellation.
    assert!(h.coord.try_mark_workflow_running("wf_cancel_test"));
    h.coord.unmark_workflow_running("wf_cancel_test");

    // Pause/resume boundary: gate step1 deterministically, pause, release, and wait for paused phase.
    let stub = StubHttpServer::start().await;
    let pause_wf = make_workflow(
        "wf_pause_test",
        "PauseBoundary",
        vec![
            make_node(
                "step1",
                "http_request",
                json!({ "url": stub.gate_url(), "method": "GET" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "step2",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![make_edge("e1", "step1", "out", "step2")],
    );

    let coord_p = h.coord.clone();
    let wf_p = pause_wf.clone();
    let pause_handle = tokio::spawn(async move {
        execute_workflow(&coord_p, &wf_p, "Manual", vec![], json!({})).await
    });

    tokio::time::timeout(Duration::from_secs(3), stub.wait_for_gate_entry())
        .await
        .expect("step1 should enter gated HTTP endpoint");

    let pause_job_id = wait_for_workflow_job_phase(
        &h.coord,
        "wf_pause_test",
        |_| true,
        "wf_pause_test appearing in active jobs",
    )
    .await;

    h.coord
        .pause_job(&pause_job_id)
        .expect("pause active workflow job");
    stub.release_gate();

    // After step1 completes, the executor must transition to the paused phase before step2 runs.
    wait_for_workflow_job_phase(
        &h.coord,
        "wf_pause_test",
        |phase| phase == "工作流已暂停",
        "wf_pause_test reaching paused phase",
    )
    .await;
    assert!(
        !pause_handle.is_finished(),
        "paused workflow must not finish before resume_job is called"
    );

    h.coord
        .resume_job(&pause_job_id)
        .expect("resume paused workflow job");

    let pause_rec = tokio::time::timeout(Duration::from_secs(3), pause_handle)
        .await
        .expect("resumed workflow should complete promptly")
        .expect("resumed workflow task should not panic")
        .expect("resumed workflow should return run record");
    assert_eq!(pause_rec.status, "success");
    assert_eq!(find_node(&pause_rec, "step1").status, "success");
    assert_eq!(find_node(&pause_rec, "step2").status, "success");
}

#[tokio::test]
async fn test_cron_schedule_edge_cases_and_workflow_trigger_integration() {
    let local_dt = |y: i32, m: u32, d: u32, hh: u32, mm: u32| {
        Local
            .with_ymd_and_hms(y, m, d, hh, mm, 0)
            .earliest()
            .expect("valid local datetime")
    };

    // Valid syntax edge cases including DOW 0/7 normalization, steps > max, and whitespace.
    for expr in [
        "* * * * *",
        "0 0 1 1 0",
        "59 23 31 12 7",
        "0/100 0/24 1/31 1/12 0/7",
        "10-50/10 0-23/6 1-31/15 1-12/4 1-5",
        "  5,15,25   2,14   *   *   0,6,7  ",
        "0 12 * * 5-7",
    ] {
        assert!(
            validate_cron_expr(expr).is_ok(),
            "expected valid cron expression: '{}'",
            expr
        );
    }

    // Invalid syntax rejection.
    for bad in [
        "",
        "   ",
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "* * 32 * *",
        "* * * 0 *",
        "* * * 13 *",
        "* * * * 8",
        "*/0 * * * *",
        "5-15/0 * * * *",
        "*/NaN * * * *",
        "20-10 * * * *",
        "1,,3 * * * *",
        ",1 * * * *",
        "1, * * * *",
        "foo * * * *",
    ] {
        assert!(
            validate_cron_expr(bad).is_err(),
            "expected invalid cron expression to be rejected: '{}'",
            bad
        );
    }

    // Boundary matching: leap day, year edges, step offsets, and Sunday 0/7 equivalence.
    let leap_day = local_dt(2024, 2, 29, 0, 0);
    assert!(cron_matches_local("0 0 29 2 *", &leap_day).unwrap());
    assert!(!cron_matches_local("0 0 28 2 *", &leap_day).unwrap());

    let sunday = local_dt(2026, 12, 6, 3, 25);
    assert!(cron_matches_local("5/20 3 * * 0", &sunday).unwrap());
    assert!(cron_matches_local("5/20 3 * * 7", &sunday).unwrap());
    assert!(!cron_matches_local("5/20 3 * * 1-6", &sunday).unwrap());

    // Range `5-7` normalizes end 7 -> 6 (Friday..Saturday), while `7-6` normalizes start 7 -> 0.
    let saturday = local_dt(2026, 12, 12, 12, 0);
    assert!(cron_matches_local("0 12 * * 5-7", &saturday).unwrap());
    assert!(cron_matches_local("25 3 * * 7-6", &sunday).unwrap());

    // Integrated workflow trigger test: one workflow with matching cron, non-matching cron,
    // and empty cron; verifies selective branch firing, scheduled_minute payload, and dedup.
    let h = TestHarness::new().await;
    let stub = StubHttpServer::start().await;
    let non_matching_min = (Local::now().minute() + 30) % 60;
    let non_matching_cron = format!("{} * * * *", non_matching_min);

    let multi_cron_wf = make_workflow(
        "wf_cron_multi",
        "MultiCronWF",
        vec![
            make_node(
                "c_match",
                "trigger_cron",
                json!({ "cron": "* * * * *" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_miss",
                "trigger_cron",
                json!({ "cron": non_matching_cron }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c_empty",
                "trigger_cron",
                json!({ "cron": "" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "hook_hit",
                "http_request",
                json!({
                    "method": "POST",
                    "url": stub.capture_url(),
                    "body": "src={{trigger_source}}|pl={{payload}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "miss_step",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "c_match", "out", "hook_hit"),
            make_edge("e2", "c_miss", "out", "miss_step"),
        ],
    );

    let mut disabled_wf = make_workflow(
        "wf_cron_off",
        "DisabledCronWF",
        vec![make_node(
            "c_off",
            "trigger_cron",
            json!({ "cron": "* * * * *" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    disabled_wf.enabled = false;

    let bad_cron_wf = make_workflow(
        "wf_cron_invalid",
        "InvalidCronWF",
        vec![make_node(
            "c_bad",
            "trigger_cron",
            json!({ "cron": "bad expr" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );

    h.db.upsert_workflow(&multi_cron_wf).await.unwrap();
    h.db.upsert_workflow(&disabled_wf).await.unwrap();
    h.db.upsert_workflow(&bad_cron_wf).await.unwrap();

    // Shutdown active suppresses cron ticks completely.
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    let mut tasks = tokio::task::JoinSet::new();
    let mut fired_minutes = HashMap::new();
    tick_cron_workflows(&h.coord, &mut fired_minutes, &shutdown_rx, &mut tasks).await;
    assert_eq!(tasks.len(), 0);
    assert!(fired_minutes.is_empty());

    // Enable ticks and verify selective firing + same-minute deduplication.
    shutdown_tx.send(false).unwrap();
    let pre_min = Local::now().format("%Y-%m-%d %H:%M").to_string();
    tick_cron_workflows(&h.coord, &mut fired_minutes, &shutdown_rx, &mut tasks).await;
    let post_min = Local::now().format("%Y-%m-%d %H:%M").to_string();

    assert_eq!(tasks.len(), 1);
    assert!(fired_minutes.contains_key("wf_cron_multi:c_match"));
    assert!(!fired_minutes.contains_key("wf_cron_multi:c_miss"));
    assert!(!fired_minutes.contains_key("wf_cron_multi:c_empty"));
    assert!(!fired_minutes.contains_key("wf_cron_off:c_off"));
    assert!(!fired_minutes.contains_key("wf_cron_invalid:c_bad"));

    if pre_min == post_min {
        tick_cron_workflows_with_loaded(
            &h.coord,
            vec![multi_cron_wf.clone(), disabled_wf.clone()],
            &mut fired_minutes,
            &shutdown_rx,
            &mut tasks,
        );
        assert_eq!(
            tasks.len(),
            1,
            "duplicate tick within the same minute must be deduplicated"
        );
    }

    while tasks.join_next().await.is_some() {}

    let runs = h.db.list_workflow_runs("wf_cron_multi", 10).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger_source, "CronSchedule");
    assert_eq!(find_node(&runs[0], "c_match").status, "success");
    assert_eq!(find_node(&runs[0], "hook_hit").status, "success");
    assert_eq!(find_node(&runs[0], "c_miss").status, "skipped");
    assert_eq!(find_node(&runs[0], "miss_step").status, "skipped");

    let calls = stub.calls();
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0].body.contains("src=CronSchedule")
            && calls[0].body.contains("\"scheduled_minute\""),
        "expected CronSchedule source and scheduled_minute payload, got: {}",
        calls[0].body
    );

    // Simulating minute rollover via fired_minutes allows the next tick to fire again.
    fired_minutes.insert(
        "wf_cron_multi:c_match".to_string(),
        "2000-01-01 00:00".to_string(),
    );
    tick_cron_workflows_with_loaded(
        &h.coord,
        vec![multi_cron_wf.clone()],
        &mut fired_minutes,
        &shutdown_rx,
        &mut tasks,
    );
    assert_eq!(tasks.len(), 1);
    while tasks.join_next().await.is_some() {}
    assert_eq!(
        h.db.list_workflow_runs("wf_cron_multi", 10)
            .await
            .unwrap()
            .len(),
        2
    );
    assert!(h
        .db
        .list_workflow_runs("wf_cron_off", 10)
        .await
        .unwrap()
        .is_empty());
    assert!(h
        .db
        .list_workflow_runs("wf_cron_invalid", 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn test_internal_event_dispatch_filters_and_payload_forwarding() {
    let h = TestHarness::new().await;
    let delay0 = || json!({ "seconds": 0 });

    // Matches event_type + wildcard drive_id + exact task_id, and checks payload downstream.
    let wf_match = make_workflow(
        "wf_ev_task_match",
        "EventTaskMatch",
        vec![
            make_node(
                "ev_a",
                "trigger_event",
                json!({ "event_type": "task_completed", "drive_id": "", "task_id": "t_42" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "cond",
                "condition",
                json!({ "rule": "payload_contains", "keyword": "anime_season" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("hit", "delay", delay0(), WorkflowErrorPolicy::Stop),
            make_node("miss", "delay", delay0(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "ev_a", "out", "cond"),
            make_edge("e2", "cond", "true", "hit"),
            make_edge("e3", "cond", "false", "miss"),
        ],
    );

    let wf_wrong_task = make_workflow(
        "wf_ev_wrong_task",
        "EventWrongTask",
        vec![make_node(
            "ev_b",
            "trigger_event",
            json!({ "event_type": "task_completed", "task_id": "t_99" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );

    let mut wf_disabled = make_workflow(
        "wf_ev_disabled",
        "EventDisabled",
        vec![make_node(
            "ev_c",
            "trigger_event",
            json!({ "event_type": "task_completed" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    wf_disabled.enabled = false;

    h.db.upsert_workflow(&wf_match).await.unwrap();
    h.db.upsert_workflow(&wf_wrong_task).await.unwrap();
    h.db.upsert_workflow(&wf_disabled).await.unwrap();

    dispatch_internal_event(
        h.coord.clone(),
        "task_completed",
        Some("drv_any".to_string()),
        Some("t_42".to_string()),
        json!({ "tag": "Anime_Season_2026" }),
    );

    let runs = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let list =
                h.db.list_workflow_runs("wf_ev_task_match", 10)
                    .await
                    .unwrap();
            if list.iter().any(|r| r.status != "running") {
                return list;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("matching internal event workflow should execute");

    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger_source, "Event:task_completed");
    assert_eq!(runs[0].status, "success");
    assert_eq!(
        find_node(&runs[0], "cond").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(find_node(&runs[0], "hit").status, "success");
    assert_eq!(find_node(&runs[0], "miss").status, "skipped");

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h
        .db
        .list_workflow_runs("wf_ev_wrong_task", 10)
        .await
        .unwrap()
        .is_empty());
    assert!(h
        .db
        .list_workflow_runs("wf_ev_disabled", 10)
        .await
        .unwrap()
        .is_empty());
}

fn make_cloud_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
    md5: &str,
) -> strmflow::models::CloudNode {
    strmflow::models::CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".to_string()
        } else {
            "video/x-matroska".to_string()
        },
        is_dir,
        size,
        md5_checksum: md5.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

async fn seed_rw_dedupe_drive(
    h: &TestHarness,
    drive_id: &str,
    acc_id: &str,
    include_mismatch: bool,
) -> strmflow::models::DriveRecord {
    let mut acc = h.seed_account(acc_id).await;
    acc.read_only_lock = false;
    h.db.upsert_account(&acc).await.unwrap();
    let drv = h.seed_drive(drive_id, acc_id, "tok_dd_0").await;

    let mut nodes = vec![
        make_cloud_node(drive_id, "fld_lib", drive_id, "Movies", true, 0, ""),
        make_cloud_node(
            drive_id,
            "dup_id_1",
            "fld_lib",
            "Identical.mkv",
            false,
            4096,
            "md5_same",
        ),
        make_cloud_node(
            drive_id,
            "dup_id_2",
            "fld_lib",
            "Identical.mkv",
            false,
            4096,
            "md5_same",
        ),
    ];
    if include_mismatch {
        nodes.push(make_cloud_node(
            drive_id,
            "dup_mm_1",
            "fld_lib",
            "Mismatch.mkv",
            false,
            8192,
            "md5_big",
        ));
        nodes.push(make_cloud_node(
            drive_id,
            "dup_mm_2",
            "fld_lib",
            "Mismatch.mkv",
            false,
            2048,
            "md5_small",
        ));
    }
    h.db.replace_drive_tree(&drv, &nodes).await.unwrap();
    drv
}

#[tokio::test]
async fn test_drive_dedupe_dag_dry_run_live_condition_and_template_interpolation() {
    let h = TestHarness::new().await;
    let stub = StubHttpServer::start().await;
    seed_rw_dedupe_drive(&h, "drv_dd_dag", "acc_dd_dag", true).await;

    let build_wf = |wf_id: &str, dry_run: bool| {
        make_workflow(
            wf_id,
            "DedupePipeline",
            vec![
                make_node(
                    "trig",
                    "trigger_manual",
                    json!({}),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "dedupe",
                    "drive_dedupe",
                    json!({
                        "drive_id": "drv_dd_dag",
                        "dry_run": dry_run,
                        "size_mismatch_policy": "skip",
                        "concurrency": 1
                    }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "cond_found",
                    "condition",
                    json!({ "rule": "prev_dedupe_found", "threshold": 2 }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "hook_found",
                    "http_request",
                    json!({
                        "method": "POST",
                        "url": stub.capture_url(),
                        "body": "dup={{dedupe_found}}|ch={{changed_count}}|sum={{summary}}"
                    }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "skip_branch",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
            ],
            vec![
                make_edge("e1", "trig", "out", "dedupe"),
                make_edge("e2", "dedupe", "out", "cond_found"),
                make_edge("e3", "cond_found", "true", "hook_found"),
                make_edge("e4", "cond_found", "false", "skip_branch"),
            ],
        )
    };

    // Dry-run previews duplicate counts without mutating cloud files.
    let dry_rec = execute_workflow(
        &h.coord,
        &build_wf("wf_dd_dry", true),
        "Manual",
        vec![],
        json!({}),
    )
    .await
    .unwrap();
    assert_eq!(dry_rec.status, "success");
    let dry_dd = find_node(&dry_rec, "dedupe");
    assert!(dry_dd.summary.starts_with("[预览] "));
    assert_eq!(dry_dd.changed_count, 1);
    assert_eq!(
        find_node(&dry_rec, "cond_found").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(find_node(&dry_rec, "skip_branch").status, "skipped");
    assert!(h.mock.patch_requests().is_empty());
    let calls_after_dry = stub.calls();
    assert_eq!(calls_after_dry.len(), 1);
    assert!(
        calls_after_dry[0].body.contains("dup=2|ch=1|sum="),
        "expected interpolated dedupe_found=2 and changed_count=1, got: {}",
        calls_after_dry[0].body
    );

    // Live run performs cloud PATCH mutations and propagates identical counts downstream.
    let live_rec = execute_workflow(
        &h.coord,
        &build_wf("wf_dd_live", false),
        "Manual",
        vec![],
        json!({}),
    )
    .await
    .unwrap();
    assert_eq!(live_rec.status, "success");
    let live_dd = find_node(&live_rec, "dedupe");
    assert!(!live_dd.summary.contains("[预览]"));
    assert_eq!(live_dd.changed_count, 1);
    assert_eq!(
        find_node(&live_rec, "cond_found").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(h.mock.patch_requests().len(), 1);
    let calls_after_live = stub.calls();
    assert_eq!(calls_after_live.len(), 2);
    assert!(
        calls_after_live[1].body.contains("dup=2|ch=1|sum="),
        "expected interpolated live dedupe counts, got: {}",
        calls_after_live[1].body
    );
}

#[tokio::test]
async fn test_drive_dedupe_patch_fault_stop_and_continue_error_policies() {
    let h = TestHarness::new().await;
    let stub = StubHttpServer::start().await;
    seed_rw_dedupe_drive(&h, "drv_dd_err", "acc_dd_err", false).await;

    // Fault both identical duplicate IDs so whichever item dedupe trashes produces rep.errors.
    let fault = MockResponse::err(
        StatusCode::BAD_REQUEST,
        json!({ "error": { "code": 400, "message": "simulated trash failure" } }),
    );
    h.mock.set_patch_fault("dup_id_1", fault.clone());
    h.mock.set_patch_fault("dup_id_2", fault);

    let stop_wf = make_workflow(
        "wf_dd_stop",
        "DedupeStopOnError",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "dedupe",
                "drive_dedupe",
                json!({ "drive_id": "drv_dd_err", "dry_run": false, "concurrency": 1 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "down_hook",
                "http_request",
                json!({ "method": "POST", "url": stub.capture_url(), "body": "should-not-run" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "dedupe"),
            make_edge("e2", "dedupe", "out", "down_hook"),
        ],
    );
    let stop_rec = execute_workflow(&h.coord, &stop_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(stop_rec.status, "partial");
    let stop_dd = find_node(&stop_rec, "dedupe");
    assert_eq!(stop_dd.status, "failed");
    assert!(
        stop_dd.error.as_deref().unwrap_or("").contains("错误 1 条"),
        "expected rep.errors bailout, got: {:?}",
        stop_dd.error
    );
    assert_eq!(find_node(&stop_rec, "down_hook").status, "skipped");
    assert!(stub.calls().is_empty());

    let cont_wf = make_workflow(
        "wf_dd_continue",
        "DedupeContinueOnError",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "dedupe",
                "drive_dedupe",
                json!({ "drive_id": "drv_dd_err", "dry_run": false, "concurrency": 1 }),
                WorkflowErrorPolicy::Continue,
            ),
            make_node(
                "cond_err",
                "condition",
                json!({ "rule": "prev_errors_empty" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "down_hook",
                "http_request",
                json!({ "method": "POST", "url": stub.capture_url(), "body": "continued" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "dedupe"),
            make_edge("e2", "dedupe", "out", "cond_err"),
            make_edge("e3", "dedupe", "out", "down_hook"),
        ],
    );
    let cont_rec = execute_workflow(&h.coord, &cont_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(cont_rec.status, "partial");
    assert_eq!(find_node(&cont_rec, "dedupe").status, "failed");
    assert_eq!(
        find_node(&cont_rec, "cond_err").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(find_node(&cont_rec, "down_hook").status, "success");
    assert_eq!(stub.calls().len(), 1);
    assert_eq!(stub.calls()[0].body, "continued");
}

#[tokio::test]
async fn test_drive_incremental_and_task_sync_incremental_api_multi_task_metrics() {
    let h = TestHarness::new().await;
    h.seed_account("acc_inc").await;
    let drv = h.seed_drive("drv_inc", "acc_inc", "tok_inc_0").await;

    let strm_movies = h.temp_dir.path().join("strm_movies");
    let strm_shows = h.temp_dir.path().join("strm_shows");
    std::fs::create_dir_all(&strm_movies).unwrap();
    std::fs::create_dir_all(&strm_shows).unwrap();

    let mut task_movies = h.seed_task("task_movies", "drv_inc", "/Movies").await;
    task_movies.cloud_monitor_folder_id = "fld_movies".to_string();
    task_movies.strm_output_dir = strm_movies.to_string_lossy().to_string();
    h.db.upsert_task(&task_movies).await.unwrap();

    let mut task_shows = h.seed_task("task_shows", "drv_inc", "/Shows").await;
    task_shows.cloud_monitor_folder_id = "fld_shows".to_string();
    task_shows.strm_output_dir = strm_shows.to_string_lossy().to_string();
    h.db.upsert_task(&task_shows).await.unwrap();

    h.db.replace_drive_tree(
        &drv,
        &[
            make_cloud_node("drv_inc", "fld_movies", "drv_inc", "Movies", true, 0, ""),
            make_cloud_node("drv_inc", "fld_shows", "drv_inc", "Shows", true, 0, ""),
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_inc", "tok_inc_0")
        .await
        .unwrap();

    let batch_both = MockResponse::ok(json!({
        "newStartPageToken": "tok_inc_1",
        "changes": [
            { "fileId": "m1", "removed": false, "file": drive_video_json("m1", "fld_movies", "Movie1.mkv", 2_000_000) },
            { "fileId": "s1", "removed": false, "file": drive_video_json("s1", "fld_shows", "Show1.mkv", 2_000_000) },
            { "fileId": "s2", "removed": false, "file": drive_video_json("s2", "fld_shows", "Show2.mkv", 2_000_000) }
        ]
    }));

    // Dry-run aggregates both tasks' preview counts without writing STRMs or advancing the token.
    h.mock.push_changes(batch_both.clone());
    let dry_wf = make_workflow(
        "wf_inc_dry",
        "DriveIncDry",
        vec![make_node(
            "inc",
            "drive_incremental",
            json!({ "drive_id": "drv_inc", "dry_run": true }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    let dry_rec = execute_workflow(&h.coord, &dry_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(dry_rec.status, "success");
    let dry_node = find_node(&dry_rec, "inc");
    assert_eq!(dry_node.strm_created, 3);
    assert_eq!(dry_node.changed_count, 3);
    assert!(dry_node.summary.contains("[演练]"));
    assert!(!strm_movies.join("Movie1.strm").exists());
    assert!(!strm_shows.join("Show1.strm").exists());
    assert_eq!(
        h.db.get_drive("drv_inc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_inc_0"
    );

    // Live drive_incremental writes STRM files for both tasks, sums metrics, and advances the token.
    h.mock.push_changes(batch_both);
    let live_wf = make_workflow(
        "wf_inc_live",
        "DriveIncLive",
        vec![make_node(
            "inc",
            "drive_incremental",
            json!({ "drive_id": "drv_inc", "dry_run": false }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    let live_rec = execute_workflow(&h.coord, &live_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(live_rec.status, "success");
    let live_node = find_node(&live_rec, "inc");
    assert_eq!(live_node.strm_created, 3);
    assert_eq!(live_node.changed_count, 3);
    assert!(!live_node.summary.contains("[演练]"));
    assert!(strm_movies.join("Movie1.strm").exists());
    assert!(strm_shows.join("Show1.strm").exists());
    assert!(strm_shows.join("Show2.strm").exists());
    assert_eq!(
        h.db.get_drive("drv_inc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_inc_1"
    );

    // Incremental task_sync filters metrics strictly to the requested task.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_inc_2",
        "changes": [
            { "fileId": "m2", "removed": false, "file": drive_video_json("m2", "fld_movies", "Movie2.mkv", 2_000_000) },
            { "fileId": "s3", "removed": false, "file": drive_video_json("s3", "fld_shows", "Show3.mkv", 2_000_000) },
            { "fileId": "s4", "removed": false, "file": drive_video_json("s4", "fld_shows", "Show4.mkv", 2_000_000) }
        ]
    })));
    let task_inc_wf = make_workflow(
        "wf_task_inc_filter",
        "TaskIncFilter",
        vec![make_node(
            "ts",
            "task_sync",
            json!({ "task_id": "task_movies", "mode": "incremental_api", "dry_run": false }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    let filter_rec = execute_workflow(&h.coord, &task_inc_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(filter_rec.status, "success");
    let filter_node = find_node(&filter_rec, "ts");
    assert_eq!(filter_node.strm_created, 1);
    assert_eq!(filter_node.changed_count, 1);
    assert!(strm_movies.join("Movie2.strm").exists());
    assert!(strm_shows.join("Show3.strm").exists());

    // Zero-match fallback when changes only affect a sibling task on the same drive.
    h.mock.push_changes(MockResponse::ok(json!({
        "newStartPageToken": "tok_inc_3",
        "changes": [
            { "fileId": "s5", "removed": false, "file": drive_video_json("s5", "fld_shows", "Show5.mkv", 2_000_000) }
        ]
    })));
    let zero_rec = execute_workflow(&h.coord, &task_inc_wf, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(zero_rec.status, "success");
    let zero_node = find_node(&zero_rec, "ts");
    assert_eq!(zero_node.strm_created, 0);
    assert_eq!(zero_node.strm_deleted, 0);
    assert_eq!(zero_node.changed_count, 0);
    assert!(strm_shows.join("Show5.strm").exists());
    assert_eq!(
        h.db.get_drive("drv_inc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_inc_3"
    );
}

#[tokio::test]
async fn test_drive_pull_tree_workflow_cancel_and_timeout_release_locks() {
    let h = TestHarness::new().await;
    h.seed_account("acc_pull_gate").await;
    h.seed_drive("drv_pull_gate", "acc_pull_gate", "").await;
    h.mock.set_default_start_page_token("tok_pg_1");

    // Cancel mid-flight while paused at /drive/v3/files gate, then verify follow-up pull succeeds.
    {
        let (arrived, proceed) = h.mock.set_files_gate(1);
        let wf = make_workflow(
            "wf_pull_cancel",
            "PullCancel",
            vec![make_node(
                "pull",
                "drive_pull_tree",
                json!({ "drive_id": "drv_pull_gate" }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("drive_pull_tree should reach files gate");
        let wf_job_id = wait_for_workflow_job_phase(
            &h.coord,
            "wf_pull_cancel",
            |_| true,
            "drive_pull_tree active workflow",
        )
        .await;
        h.coord.cancel_job(&wf_job_id).unwrap();
        proceed.notify_one();

        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_pull_tree workflow must exit")
            .unwrap()
            .unwrap();
        assert_eq!(rec.status, "cancelled");
        assert!(h.coord.list_active_jobs().is_empty());

        h.mock.push_files(MockResponse::ok(json!({ "files": [] })));
        let _ = h.mock.set_files_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.pull_drive_full_tree("drv_pull_gate"),
        )
        .await
        .expect("follow-up pull_drive_full_tree should acquire lock immediately")
        .unwrap();
    }

    // Timeout mid-flight while paused at /drive/v3/files gate, then verify follow-up pull succeeds.
    {
        let (arrived, proceed) = h.mock.set_files_gate(1);
        let wf = make_workflow(
            "wf_pull_timeout",
            "PullTimeout",
            vec![make_node(
                "pull",
                "drive_pull_tree",
                json!({ "drive_id": "drv_pull_gate", "timeout_secs": 0.25 }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("timed-out drive_pull_tree should reach files gate");
        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_pull_tree workflow must exit")
            .unwrap()
            .unwrap();
        proceed.notify_one();
        assert_eq!(rec.status, "failed");
        assert!(find_node(&rec, "pull")
            .error
            .as_deref()
            .unwrap_or("")
            .contains("超时"));
        assert!(h.coord.list_active_jobs().is_empty());

        h.mock.push_files(MockResponse::ok(json!({ "files": [] })));
        let _ = h.mock.set_files_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.pull_drive_full_tree("drv_pull_gate"),
        )
        .await
        .expect("follow-up pull_drive_full_tree after timeout should acquire lock")
        .unwrap();
    }
}

#[tokio::test]
async fn test_drive_dedupe_workflow_cancel_and_timeout_release_locks() {
    let h = TestHarness::new().await;
    seed_rw_dedupe_drive(&h, "drv_dd_gate", "acc_dd_gate", false).await;

    // Cancel mid-flight while paused at PATCH gate, then verify follow-up dedupe acquires lock.
    {
        let (arrived, proceed) = h.mock.set_patch_gate(1);
        let wf = make_workflow(
            "wf_dd_cancel",
            "DedupeCancel",
            vec![make_node(
                "dedupe",
                "drive_dedupe",
                json!({ "drive_id": "drv_dd_gate", "dry_run": false, "concurrency": 1 }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("drive_dedupe should reach PATCH gate");
        let wf_job_id = wait_for_workflow_job_phase(
            &h.coord,
            "wf_dd_cancel",
            |_| true,
            "drive_dedupe active workflow",
        )
        .await;
        h.coord.cancel_job(&wf_job_id).unwrap();
        proceed.notify_one();

        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_dedupe workflow must exit")
            .unwrap()
            .unwrap();
        assert_eq!(rec.status, "cancelled");
        assert!(h.coord.list_active_jobs().is_empty());

        let _ = h.mock.set_patch_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.reconcile_drive_duplicates(
                "drv_dd_gate",
                &strmflow::models::DriveDedupeOptions::default(),
            ),
        )
        .await
        .expect("follow-up dedupe after cancel should acquire maintenance lock")
        .unwrap();
    }

    // Re-seed duplicate pair and verify timeout_secs releases maintenance lock cleanly.
    seed_rw_dedupe_drive(&h, "drv_dd_gate", "acc_dd_gate", false).await;
    {
        let (arrived, proceed) = h.mock.set_patch_gate(1);
        let wf = make_workflow(
            "wf_dd_timeout",
            "DedupeTimeout",
            vec![make_node(
                "dedupe",
                "drive_dedupe",
                json!({
                    "drive_id": "drv_dd_gate",
                    "dry_run": false,
                    "concurrency": 1,
                    "timeout_secs": 0.25
                }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("timed-out drive_dedupe should reach PATCH gate");
        // Wait until timeout_secs cancels the linked drive_dedupe job before releasing the gate.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let job_id = h
                    .coord
                    .list_active_jobs()
                    .into_iter()
                    .find(|j| j.kind == "drive_dedupe")
                    .map(|j| j.id);
                if let Some(jid) = job_id {
                    if h.coord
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
        proceed.notify_one();

        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_dedupe workflow must exit")
            .unwrap()
            .unwrap();
        assert_eq!(rec.status, "failed");
        assert!(find_node(&rec, "dedupe")
            .error
            .as_deref()
            .unwrap_or("")
            .contains("超时"));
        assert!(h.coord.list_active_jobs().is_empty());

        let _ = h.mock.set_patch_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.reconcile_drive_duplicates(
                "drv_dd_gate",
                &strmflow::models::DriveDedupeOptions::default(),
            ),
        )
        .await
        .expect("follow-up dedupe after timeout should acquire maintenance lock")
        .unwrap();
    }
}

#[tokio::test]
async fn test_task_sync_workflow_cancel_and_timeout_release_locks() {
    let h = TestHarness::new().await;
    h.seed_account("acc_ts_gate").await;
    let drv = h.seed_drive("drv_ts_gate", "acc_ts_gate", "tok_ts_0").await;

    let mut task = h.seed_task("task_ts_gate", "drv_ts_gate", "/Movies").await;
    task.cloud_monitor_folder_id = "fld_movies".to_string();
    task.download_missing_meta = true;
    task.meta_download_source = strmflow::models::MetaDownloadSource::DriveApi;
    task.meta_exts = ".nfo".to_string();
    h.db.upsert_task(&task).await.unwrap();

    let mut nfo_node = make_cloud_node(
        "drv_ts_gate",
        "meta_gate_1",
        "fld_movies",
        "Movie.nfo",
        false,
        24,
        "md5_nfo_1",
    );
    nfo_node.mime_type = "text/xml".to_string();
    h.db.replace_drive_tree(
        &drv,
        &[
            make_cloud_node(
                "drv_ts_gate",
                "fld_movies",
                "drv_ts_gate",
                "Movies",
                true,
                0,
                "",
            ),
            make_cloud_node(
                "drv_ts_gate",
                "vid_gate_1",
                "fld_movies",
                "Movie.mkv",
                false,
                2_000_000,
                "md5_vid_1",
            ),
            nfo_node,
        ],
    )
    .await
    .unwrap();
    h.db.refresh_drive_stats_and_token("drv_ts_gate", "tok_ts_0")
        .await
        .unwrap();
    h.mock
        .set_file_media("meta_gate_1", StatusCode::OK, b"<movie/>".to_vec());

    // Cancel mid-flight while paused at file_by_id metadata download gate.
    {
        let (arrived, proceed) = h.mock.set_file_by_id_gate(1);
        let wf = make_workflow(
            "wf_ts_cancel",
            "TaskSyncCancel",
            vec![make_node(
                "ts",
                "task_sync",
                json!({ "task_id": "task_ts_gate", "mode": "full_tree", "dry_run": false }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("task_sync should reach file_by_id gate");
        let wf_job_id = wait_for_workflow_job_phase(
            &h.coord,
            "wf_ts_cancel",
            |_| true,
            "task_sync active workflow",
        )
        .await;
        h.coord.cancel_job(&wf_job_id).unwrap();
        proceed.notify_one();

        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled task_sync workflow must exit")
            .unwrap()
            .unwrap();
        assert_eq!(rec.status, "cancelled");
        assert!(h.coord.list_active_jobs().is_empty());

        let _ = h.mock.set_file_by_id_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.run_task_full_sync(
                "task_ts_gate",
                strmflow::models::SyncTriggerMode::FullTree,
                false,
                false,
            ),
        )
        .await
        .expect("follow-up task_sync after cancel should acquire strm_dir_locks")
        .unwrap();
    }

    // Timeout mid-flight while paused at file_by_id metadata download gate.
    {
        let _ = std::fs::remove_file(h.strm_dir.join("Movie.nfo"));
        let (arrived, proceed) = h.mock.set_file_by_id_gate(1);
        let wf = make_workflow(
            "wf_ts_timeout",
            "TaskSyncTimeout",
            vec![make_node(
                "ts",
                "task_sync",
                json!({
                    "task_id": "task_ts_gate",
                    "mode": "full_tree",
                    "dry_run": false,
                    "timeout_secs": 0.25
                }),
                WorkflowErrorPolicy::Stop,
            )],
            vec![],
        );
        let coord_run = h.coord.clone();
        let handle = tokio::spawn(async move {
            execute_workflow(&coord_run, &wf, "Manual", vec![], json!({})).await
        });

        tokio::time::timeout(Duration::from_secs(5), arrived.notified())
            .await
            .expect("timed-out task_sync should reach file_by_id gate");
        let rec = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out task_sync workflow must exit")
            .unwrap()
            .unwrap();
        proceed.notify_one();
        assert_eq!(rec.status, "failed");
        assert!(find_node(&rec, "ts")
            .error
            .as_deref()
            .unwrap_or("")
            .contains("超时"));
        assert!(h.coord.list_active_jobs().is_empty());

        let _ = h.mock.set_file_by_id_gate(99);
        tokio::time::timeout(
            Duration::from_secs(5),
            h.coord.run_task_full_sync(
                "task_ts_gate",
                strmflow::models::SyncTriggerMode::FullTree,
                false,
                false,
            ),
        )
        .await
        .expect("follow-up task_sync after timeout should acquire strm_dir_locks")
        .unwrap();
    }
}

#[tokio::test]
async fn test_workflow_dag_duplicate_ids_orphan_edges_and_fanout_fanin_order() {
    let delay_cfg = json!({ "seconds": 0 });

    // Duplicate node IDs must be rejected by DAG validation.
    let dup_nodes = make_workflow(
        "wf_dup_nodes",
        "DupNodes",
        vec![
            make_node("dup", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("dup", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
        ],
        vec![],
    );
    assert!(
        validate_workflow_dag(&dup_nodes).is_err(),
        "duplicate node IDs must be rejected"
    );

    // Orphan edge referencing a missing source node must be rejected.
    let orphan_source = make_workflow(
        "wf_orphan_src",
        "OrphanSrc",
        vec![make_node(
            "a",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e_orphan", "missing_src", "out", "a")],
    );
    assert!(
        validate_workflow_dag(&orphan_source).is_err(),
        "edge with missing source node must be rejected"
    );

    // Multi-level fan-out/fan-in DAG must execute all branches before the final join node.
    let h = TestHarness::new().await;
    let fanout_wf = make_workflow(
        "wf_fanout_fanin",
        "FanoutFanin",
        vec![
            make_node(
                "root",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("b1", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b2", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b3", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("join", "delay", delay_cfg, WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "root", "out", "b1"),
            make_edge("e2", "root", "out", "b2"),
            make_edge("e3", "root", "out", "b3"),
            make_edge("e4", "b1", "out", "join"),
            make_edge("e5", "b2", "out", "join"),
            make_edge("e6", "b3", "out", "join"),
        ],
    );
    validate_workflow_dag(&fanout_wf).expect("fanout/fanin DAG must be valid");
    h.db.upsert_workflow(&fanout_wf)
        .await
        .expect("persist fanout workflow");

    let rec = execute_workflow(&h.coord, &fanout_wf, "Manual", vec![], json!({}))
        .await
        .expect("execute fanout/fanin workflow");
    assert_eq!(rec.status, "success");
    assert_eq!(rec.node_runs.len(), 5);
    assert_eq!(
        rec.node_runs.first().map(|n| n.node_id.as_str()),
        Some("root"),
        "root trigger must run first"
    );
    assert_eq!(
        rec.node_runs.last().map(|n| n.node_id.as_str()),
        Some("join"),
        "join node must run after all fan-out branches"
    );
    assert!(
        rec.node_runs.iter().all(|n| n.status == "success"),
        "all fan-out/fan-in nodes must succeed"
    );
}
