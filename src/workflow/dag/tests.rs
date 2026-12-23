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
}
