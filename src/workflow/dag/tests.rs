use super::*;
use crate::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun,
};
use crate::workflow::nodes::NodeExecResult;
use chrono::Utc;
use serde_json::json;

fn make_node(id: &str, kind: &str) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: id.into(),
        x: 0.0,
        y: 0.0,
        config: json!({"seconds": 0}),
        on_error: WorkflowErrorPolicy::Stop,
    }
}

fn make_edge(id: &str, source: &str, source_port: &str, target: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: id.into(),
        source: source.into(),
        source_port: source_port.into(),
        target: target.into(),
    }
}

fn make_workflow(nodes: Vec<WorkflowNode>, edges: Vec<WorkflowEdge>) -> WorkflowDefinition {
    WorkflowDefinition {
        id: "w1".into(),
        name: "Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "tok".into(),
        nodes,
        edges,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    }
}

fn make_exec_result(kind: &str, status: &str, branch_taken: Option<&str>) -> NodeExecResult {
    NodeExecResult {
        run: WorkflowNodeRun {
            node_id: "n1".into(),
            kind: kind.into(),
            label: "n1".into(),
            status: status.into(),
            duration_ms: 0,
            summary: String::new(),
            error: None,
            strm_created: 0,
            strm_deleted: 0,
            changed_count: 0,
            branch_taken: branch_taken.map(String::from),
        },
        dedupe_found: 0,
    }
}

#[test]
fn test_dag_cycle_detection() {
    let cyclic = make_workflow(
        vec![make_node("a", "delay"), make_node("b", "delay")],
        vec![
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "b", "out", "a"),
        ],
    );
    assert!(validate_workflow_dag(&cyclic).is_err());
}

#[test]
fn test_workflow_graph_entry_precedence_and_reachability() {
    let wf = make_workflow(
        vec![
            make_node("manual", "trigger_manual"),
            make_node("cron", "trigger_cron"),
            make_node("step", "delay"),
            make_node("orphan", "delay"),
        ],
        vec![
            make_edge("e1", "manual", "out", "step"),
            make_edge("e2", "cron", "out", "step"),
            make_edge("e3", "orphan", "out", "step"),
        ],
    );

    let explicit_graph = WorkflowGraph::build(&wf, vec!["cron".into(), "missing".into()]);
    assert!(explicit_graph.entry_set.contains("cron"));
    assert_eq!(explicit_graph.entry_set.len(), 1);
    assert!(explicit_graph.reachable.contains("cron"));
    assert!(explicit_graph.reachable.contains("step"));
    assert!(!explicit_graph.reachable.contains("manual"));
    assert!(!explicit_graph.reachable.contains("orphan"));

    let states = explicit_graph.initial_edge_states(&wf);
    assert_eq!(states.get("e2"), Some(&EdgeState::Pending));
    assert_eq!(states.get("e1"), Some(&EdgeState::Inactive));
    assert_eq!(states.get("e3"), Some(&EdgeState::Inactive));

    let manual_fallback = WorkflowGraph::build(&wf, vec!["missing".into()]);
    assert!(manual_fallback.entry_set.contains("manual"));
    assert_eq!(manual_fallback.entry_set.len(), 1);
}

#[test]
fn test_edge_state_for_outgoing_transitions() {
    let edge_true = make_edge("et", "c", "true", "b");
    let edge_false = make_edge("ef", "c", "false", "b");
    let edge_out = make_edge("eo", "c", "out", "b");

    let cancelled = make_exec_result("delay", "cancelled", None);
    assert_eq!(
        EdgeState::for_outgoing(&cancelled, WorkflowErrorPolicy::Continue, &edge_out),
        EdgeState::Inactive
    );

    let failed = make_exec_result("delay", "failed", None);
    assert_eq!(
        EdgeState::for_outgoing(&failed, WorkflowErrorPolicy::Stop, &edge_out),
        EdgeState::Inactive
    );
    assert_eq!(
        EdgeState::for_outgoing(&failed, WorkflowErrorPolicy::Continue, &edge_out),
        EdgeState::Active
    );

    let cond_true = make_exec_result("condition", "success", Some("true"));
    assert_eq!(
        EdgeState::for_outgoing(&cond_true, WorkflowErrorPolicy::Stop, &edge_true),
        EdgeState::Active
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_true, WorkflowErrorPolicy::Stop, &edge_false),
        EdgeState::Inactive
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_true, WorkflowErrorPolicy::Stop, &edge_out),
        EdgeState::Active
    );

    let cond_default = make_exec_result("condition", "success", None);
    assert_eq!(
        EdgeState::for_outgoing(&cond_default, WorkflowErrorPolicy::Stop, &edge_false),
        EdgeState::Active
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_default, WorkflowErrorPolicy::Stop, &edge_true),
        EdgeState::Inactive
    );

    let cond_failed = make_exec_result("condition", "failed", None);
    assert_eq!(
        EdgeState::for_outgoing(&cond_failed, WorkflowErrorPolicy::Stop, &edge_false),
        EdgeState::Inactive
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_failed, WorkflowErrorPolicy::Continue, &edge_false),
        EdgeState::Active
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_failed, WorkflowErrorPolicy::Continue, &edge_out),
        EdgeState::Active
    );
    assert_eq!(
        EdgeState::for_outgoing(&cond_failed, WorkflowErrorPolicy::Continue, &edge_true),
        EdgeState::Inactive
    );
}

#[test]
fn test_dag_validation_edge_cases() {
    let empty_wf = make_workflow(vec![], vec![]);
    assert!(validate_workflow_dag(&empty_wf).is_ok());

    let blank_id = make_workflow(vec![make_node("   ", "delay")], vec![]);
    assert!(validate_workflow_dag(&blank_id)
        .unwrap_err()
        .to_string()
        .contains("不能为空"));

    let dup_id = make_workflow(
        vec![make_node("a", "delay"), make_node("a", "merge")],
        vec![],
    );
    assert!(validate_workflow_dag(&dup_id)
        .unwrap_err()
        .to_string()
        .contains("重复节点 ID"));

    let mut bad_cron = make_node("c1", "trigger_cron");
    bad_cron.config = json!({"cron": "bad cron expr"});
    assert!(validate_workflow_dag(&make_workflow(vec![bad_cron], vec![])).is_err());

    let mut empty_cron = make_node("c2", "trigger_cron");
    empty_cron.config = json!({"cron": "   "});
    assert!(validate_workflow_dag(&make_workflow(vec![empty_cron], vec![])).is_ok());

    let mut valid_cron = make_node("c3", "trigger_cron");
    valid_cron.config = json!({"cron": "*/15 * * * *"});
    assert!(validate_workflow_dag(&make_workflow(vec![valid_cron], vec![])).is_ok());

    let self_loop = make_workflow(
        vec![make_node("a", "delay")],
        vec![make_edge("e1", "a", "out", "a")],
    );
    assert!(validate_workflow_dag(&self_loop)
        .unwrap_err()
        .to_string()
        .contains("不能连线到自身"));

    let dangling_target = make_workflow(
        vec![make_node("a", "delay")],
        vec![make_edge("e1", "a", "out", "missing")],
    );
    assert!(validate_workflow_dag(&dangling_target)
        .unwrap_err()
        .to_string()
        .contains("不存在节点"));

    let dangling_source = make_workflow(
        vec![make_node("b", "delay")],
        vec![make_edge("e1", "missing", "out", "b")],
    );
    assert!(validate_workflow_dag(&dangling_source)
        .unwrap_err()
        .to_string()
        .contains("不存在节点"));

    let three_cycle = make_workflow(
        vec![
            make_node("a", "delay"),
            make_node("b", "delay"),
            make_node("c", "delay"),
        ],
        vec![
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "b", "out", "c"),
            make_edge("e3", "c", "out", "a"),
        ],
    );
    assert!(validate_workflow_dag(&three_cycle)
        .unwrap_err()
        .to_string()
        .contains("循环连线"));

    // Diamond DAG has reconverging paths but no cycle.
    let diamond = make_workflow(
        vec![
            make_node("a", "trigger_manual"),
            make_node("b", "delay"),
            make_node("c", "delay"),
            make_node("d", "merge"),
        ],
        vec![
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "a", "out", "c"),
            make_edge("e3", "b", "out", "d"),
            make_edge("e4", "c", "out", "d"),
        ],
    );
    assert!(validate_workflow_dag(&diamond).is_ok());
}

#[test]
fn test_workflow_graph_zero_indegree_root_fallback() {
    let wf = make_workflow(
        vec![
            make_node("root_a", "delay"),
            make_node("root_b", "delay"),
            make_node("child", "merge"),
        ],
        vec![
            make_edge("e1", "root_a", "out", "child"),
            make_edge("e2", "root_b", "out", "child"),
        ],
    );

    let graph = WorkflowGraph::build(&wf, vec![]);
    assert_eq!(graph.entry_set.len(), 2);
    assert!(graph.entry_set.contains("root_a"));
    assert!(graph.entry_set.contains("root_b"));
    assert!(!graph.entry_set.contains("child"));
    assert_eq!(graph.reachable.len(), 3);

    let states = graph.initial_edge_states(&wf);
    assert_eq!(states.get("e1"), Some(&EdgeState::Pending));
    assert_eq!(states.get("e2"), Some(&EdgeState::Pending));
}

#[test]
fn test_dag_validation_rejects_blank_or_duplicate_edge_ids_and_non_string_cron() {
    let blank_edge_id = make_workflow(
        vec![make_node("a", "delay"), make_node("b", "delay")],
        vec![make_edge("   ", "a", "out", "b")],
    );
    assert!(validate_workflow_dag(&blank_edge_id)
        .unwrap_err()
        .to_string()
        .contains("连线 ID 不能为空"));

    let dup_edge_id = make_workflow(
        vec![
            make_node("a", "condition"),
            make_node("b", "delay"),
            make_node("c", "delay"),
        ],
        vec![
            make_edge("dup_e", "a", "true", "b"),
            make_edge("dup_e", "a", "false", "c"),
        ],
    );
    assert!(validate_workflow_dag(&dup_edge_id)
        .unwrap_err()
        .to_string()
        .contains("重复连线 ID"));

    let mut non_string_cron = make_node("c_num", "trigger_cron");
    non_string_cron.config = json!({"cron": 12345});
    assert!(
        validate_workflow_dag(&make_workflow(vec![non_string_cron], vec![]))
            .unwrap_err()
            .to_string()
            .contains("必须是字符串")
    );

    // Explicit null cron config is treated as unset for JSON backward compatibility.
    let mut null_cron = make_node("c_null", "trigger_cron");
    null_cron.config = json!({"cron": null});
    assert!(validate_workflow_dag(&make_workflow(vec![null_cron], vec![])).is_ok());

    // Disconnected component containing a cycle must still be rejected even when main path is acyclic.
    let disconnected_cycle = make_workflow(
        vec![
            make_node("start", "trigger_manual"),
            make_node("ok", "delay"),
            make_node("x", "delay"),
            make_node("y", "delay"),
        ],
        vec![
            make_edge("e1", "start", "out", "ok"),
            make_edge("e2", "x", "out", "y"),
            make_edge("e3", "y", "out", "x"),
        ],
    );
    assert!(validate_workflow_dag(&disconnected_cycle)
        .unwrap_err()
        .to_string()
        .contains("循环连线"));
}

#[test]
fn test_dag_validation_enforces_node_edge_fanout_and_depth_bounds() {
    use super::validation::{
        MAX_WORKFLOW_DEPTH, MAX_WORKFLOW_EDGES, MAX_WORKFLOW_FAN_OUT, MAX_WORKFLOW_NODES,
    };

    let too_many_nodes = make_workflow(
        (0..=MAX_WORKFLOW_NODES)
            .map(|i| make_node(&format!("n{i}"), "delay"))
            .collect(),
        vec![],
    );
    assert!(validate_workflow_dag(&too_many_nodes)
        .unwrap_err()
        .to_string()
        .contains("节点数量"));

    let fanout_nodes: Vec<WorkflowNode> = (0..=MAX_WORKFLOW_FAN_OUT + 1)
        .map(|i| make_node(&format!("f{i}"), "delay"))
        .collect();
    let fanout_edges: Vec<WorkflowEdge> = (1..=MAX_WORKFLOW_FAN_OUT + 1)
        .map(|i| make_edge(&format!("e{i}"), "f0", "out", &format!("f{i}")))
        .collect();
    assert!(
        validate_workflow_dag(&make_workflow(fanout_nodes, fanout_edges))
            .unwrap_err()
            .to_string()
            .contains("出度连线数")
    );

    let depth_nodes: Vec<WorkflowNode> = (0..=MAX_WORKFLOW_DEPTH)
        .map(|i| make_node(&format!("d{i}"), "delay"))
        .collect();
    let depth_edges: Vec<WorkflowEdge> = (0..MAX_WORKFLOW_DEPTH)
        .map(|i| {
            make_edge(
                &format!("ed{i}"),
                &format!("d{i}"),
                "out",
                &format!("d{}", i + 1),
            )
        })
        .collect();
    assert!(
        validate_workflow_dag(&make_workflow(depth_nodes, depth_edges))
            .unwrap_err()
            .to_string()
            .contains("最大执行深度")
    );

    // Exact depth limit must be accepted.
    let exact_depth_nodes: Vec<WorkflowNode> = (0..MAX_WORKFLOW_DEPTH)
        .map(|i| make_node(&format!("ok{i}"), "delay"))
        .collect();
    let exact_depth_edges: Vec<WorkflowEdge> = (0..MAX_WORKFLOW_DEPTH - 1)
        .map(|i| {
            make_edge(
                &format!("eok{i}"),
                &format!("ok{i}"),
                "out",
                &format!("ok{}", i + 1),
            )
        })
        .collect();
    assert!(validate_workflow_dag(&make_workflow(exact_depth_nodes, exact_depth_edges)).is_ok());

    // Excess total edge count is rejected early.
    let edge_cap_nodes: Vec<WorkflowNode> = (0..64)
        .map(|i| make_node(&format!("ec{i}"), "delay"))
        .collect();
    let mut edge_cap_edges = Vec::with_capacity(MAX_WORKFLOW_EDGES + 1);
    for i in 0..=MAX_WORKFLOW_EDGES {
        let src = i % 32;
        let dst = 32 + ((i / 32) % 32);
        edge_cap_edges.push(make_edge(
            &format!("ec_e{i}"),
            &format!("ec{src}"),
            "out",
            &format!("ec{dst}"),
        ));
    }
    assert!(
        validate_workflow_dag(&make_workflow(edge_cap_nodes, edge_cap_edges))
            .unwrap_err()
            .to_string()
            .contains("连线数量")
    );
}

#[test]
fn test_workflow_graph_build_ignores_dangling_edges_defensively() {
    let wf = make_workflow(
        vec![make_node("a", "trigger_manual"), make_node("b", "delay")],
        vec![
            make_edge("e_valid", "a", "out", "b"),
            make_edge("e_bad_target", "a", "out", "ghost_target"),
            make_edge("e_bad_source", "ghost_source", "out", "b"),
        ],
    );
    let graph = WorkflowGraph::build(&wf, vec!["a".into()]);
    assert_eq!(graph.reachable.len(), 2);
    assert!(graph.reachable.contains("a"));
    assert!(graph.reachable.contains("b"));
    assert!(!graph.reachable.contains("ghost_target"));
    assert_eq!(graph.outgoing.get("a").map(Vec::len), Some(1));
    assert_eq!(graph.incoming.get("b").map(Vec::len), Some(1));
}
