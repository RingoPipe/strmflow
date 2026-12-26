use crate::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun,
};
use crate::workflow::dag::{EdgeState, WorkflowGraph};
use crate::workflow::nodes::NodeExecResult;
use crate::workflow::template::UpstreamContext;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) struct ExecState {
    edge_states: HashMap<String, EdgeState>,
    done_nodes: HashSet<String>,
    scheduled_nodes: HashSet<String>,
    results_by_node: HashMap<String, NodeExecResult>,
    pub(super) ordered_runs: Vec<WorkflowNodeRun>,
    pub(super) completed_reachable: usize,
}

impl ExecState {
    pub(super) fn new(wf: &WorkflowDefinition, graph: &WorkflowGraph) -> Self {
        let mut done_nodes = HashSet::new();
        let mut ordered_runs = Vec::new();
        for n in &wf.nodes {
            if !graph.reachable.contains(&n.id) {
                done_nodes.insert(n.id.clone());
                ordered_runs.push(skipped_node_run(n, "不在本次触发分支路径上"));
            }
        }
        Self {
            edge_states: graph.initial_edge_states(wf),
            done_nodes,
            scheduled_nodes: HashSet::new(),
            results_by_node: HashMap::new(),
            ordered_runs,
            completed_reachable: 0,
        }
    }

    pub(super) fn collect_ready_and_skipped(
        &mut self,
        wf: &WorkflowDefinition,
        graph: &WorkflowGraph,
        trigger_payload: &Value,
    ) -> Vec<(WorkflowNode, UpstreamContext)> {
        let mut newly_ready = Vec::new();
        loop {
            let mut newly_skipped = Vec::new();
            for n in &wf.nodes {
                if self.done_nodes.contains(&n.id) || self.scheduled_nodes.contains(&n.id) {
                    continue;
                }
                if graph.entry_set.contains(&n.id) {
                    self.scheduled_nodes.insert(n.id.clone());
                    newly_ready.push((
                        n.clone(),
                        UpstreamContext {
                            ok: true,
                            trigger_payload: trigger_payload.clone(),
                            ..Default::default()
                        },
                    ));
                    continue;
                }
                let inc = graph.incoming.get(&n.id).map_or(&[][..], Vec::as_slice);
                if inc
                    .iter()
                    .any(|e| self.edge_states.get(&e.id).copied() == Some(EdgeState::Pending))
                {
                    continue;
                }
                let active_parents: Vec<&WorkflowEdge> = inc
                    .iter()
                    .filter(|e| self.edge_states.get(&e.id).copied() == Some(EdgeState::Active))
                    .collect();
                if active_parents.is_empty() {
                    newly_skipped.push(n.clone());
                } else {
                    let ctx = UpstreamContext::aggregate(
                        &active_parents,
                        &self.results_by_node,
                        trigger_payload,
                    );
                    self.scheduled_nodes.insert(n.id.clone());
                    newly_ready.push((n.clone(), ctx));
                }
            }
            if newly_skipped.is_empty() {
                break;
            }
            self.apply_skipped(&newly_skipped, &graph.outgoing);
        }
        newly_ready
    }

    fn apply_skipped(
        &mut self,
        newly_skipped: &[WorkflowNode],
        outgoing: &HashMap<String, Vec<WorkflowEdge>>,
    ) {
        for sn in newly_skipped {
            self.done_nodes.insert(sn.id.clone());
            self.completed_reachable += 1;
            if let Some(outs) = outgoing.get(&sn.id) {
                for e in outs {
                    self.edge_states.insert(e.id.clone(), EdgeState::Inactive);
                }
            }
            self.ordered_runs
                .push(skipped_node_run(sn, "上游条件未命中或已中止"));
        }
    }

    pub(super) fn apply_node_result(
        &mut self,
        res: NodeExecResult,
        on_error: WorkflowErrorPolicy,
        outgoing: &HashMap<String, Vec<WorkflowEdge>>,
    ) {
        let nid = res.run.node_id.clone();
        self.done_nodes.insert(nid.clone());
        self.completed_reachable += 1;
        if let Some(outs) = outgoing.get(&nid) {
            for e in outs {
                let st = EdgeState::for_outgoing(&res, on_error, e);
                self.edge_states.insert(e.id.clone(), st);
            }
        }
        self.ordered_runs.push(res.run.clone());
        self.results_by_node.insert(nid, res);
    }

    pub(super) fn mark_remaining_cancelled_skipped(&mut self, wf: &WorkflowDefinition) {
        for n in &wf.nodes {
            if self.done_nodes.insert(n.id.clone()) {
                self.completed_reachable += 1;
                self.ordered_runs.push(skipped_node_run(n, "工作流已取消"));
            }
        }
    }
}

fn skipped_node_run(node: &WorkflowNode, summary: &str) -> WorkflowNodeRun {
    WorkflowNodeRun {
        node_id: node.id.clone(),
        label: node.label.clone(),
        kind: node.kind.clone(),
        status: "skipped".to_string(),
        duration_ms: 0,
        summary: summary.to_string(),
        error: None,
        branch_taken: None,
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use serde_json::json;

    fn mk_node(id: &str, kind: &str) -> WorkflowNode {
        WorkflowNode {
            id: id.into(),
            kind: kind.into(),
            label: id.into(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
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

    fn mk_wf(nodes: Vec<WorkflowNode>, edges: Vec<WorkflowEdge>) -> WorkflowDefinition {
        WorkflowDefinition {
            id: "wf_state".into(),
            name: "StateWF".into(),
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

    fn mk_result(
        node_id: &str,
        kind: &str,
        status: &str,
        branch_taken: Option<&str>,
        strm_created: usize,
    ) -> NodeExecResult {
        NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node_id.into(),
                label: node_id.into(),
                kind: kind.into(),
                status: status.into(),
                duration_ms: 5,
                summary: format!("{} done", node_id),
                error: None,
                branch_taken: branch_taken.map(String::from),
                strm_created,
                strm_deleted: 0,
                changed_count: strm_created,
            },
            dedupe_found: 0,
        }
    }

    #[test]
    fn exec_state_cascades_skips_and_aggregates_partial_active_merge() {
        let wf = mk_wf(
            vec![
                mk_node("cond", "condition"),
                mk_node("t1", "delay"),
                mk_node("t2", "delay"),
                mk_node("f1", "delay"),
                mk_node("join", "merge"),
                mk_node("orphan", "delay"),
            ],
            vec![
                mk_edge("e_t", "cond", "true", "t1"),
                mk_edge("e_t2", "t1", "out", "t2"),
                mk_edge("e_t_join", "t2", "out", "join"),
                mk_edge("e_f", "cond", "false", "f1"),
                mk_edge("e_f_join", "f1", "out", "join"),
            ],
        );
        let graph = WorkflowGraph::build(&wf, vec!["cond".into()]);
        let mut state = ExecState::new(&wf, &graph);

        // Unreachable orphan is pre-marked skipped without counting toward completed_reachable.
        assert_eq!(state.completed_reachable, 0);
        assert_eq!(state.ordered_runs.len(), 1);
        assert_eq!(state.ordered_runs[0].node_id, "orphan");
        assert_eq!(state.ordered_runs[0].status, "skipped");
        assert_eq!(state.ordered_runs[0].summary, "不在本次触发分支路径上");

        let payload = json!({"k": 1});
        let ready0 = state.collect_ready_and_skipped(&wf, &graph, &payload);
        assert_eq!(ready0.len(), 1);
        assert_eq!(ready0[0].0.id, "cond");

        // Condition takes the false branch; t1 -> t2 must cascade-skip while f1 becomes ready.
        state.apply_node_result(
            mk_result("cond", "condition", "success", Some("false"), 0),
            WorkflowErrorPolicy::Stop,
            &graph.outgoing,
        );
        let ready1 = state.collect_ready_and_skipped(&wf, &graph, &payload);
        assert_eq!(ready1.len(), 1);
        assert_eq!(ready1[0].0.id, "f1");
        assert!(state.ordered_runs.iter().any(|r| r.node_id == "t1"
            && r.status == "skipped"
            && r.summary == "上游条件未命中或已中止"));
        assert!(state
            .ordered_runs
            .iter()
            .any(|r| r.node_id == "t2" && r.status == "skipped"));

        // Completing f1 activates join even though the t2 branch is inactive.
        state.apply_node_result(
            mk_result("f1", "delay", "success", None, 4),
            WorkflowErrorPolicy::Stop,
            &graph.outgoing,
        );
        let ready2 = state.collect_ready_and_skipped(&wf, &graph, &payload);
        assert_eq!(ready2.len(), 1);
        assert_eq!(ready2[0].0.id, "join");
        assert_eq!(ready2[0].1.strm_created, 4);
        assert!(ready2[0].1.ok);
    }

    #[test]
    fn exec_state_mark_remaining_cancelled_skipped_only_marks_unfinished_nodes() {
        let wf = mk_wf(
            vec![
                mk_node("a", "delay"),
                mk_node("b", "delay"),
                mk_node("c", "delay"),
            ],
            vec![
                mk_edge("e1", "a", "out", "b"),
                mk_edge("e2", "b", "out", "c"),
            ],
        );
        let graph = WorkflowGraph::build(&wf, vec!["a".into()]);
        let mut state = ExecState::new(&wf, &graph);

        state.apply_node_result(
            mk_result("a", "delay", "success", None, 0),
            WorkflowErrorPolicy::Stop,
            &graph.outgoing,
        );
        state.mark_remaining_cancelled_skipped(&wf);
        // Calling a second time must be idempotent and never duplicate records.
        state.mark_remaining_cancelled_skipped(&wf);

        assert_eq!(state.ordered_runs.len(), 3);
        assert_eq!(state.completed_reachable, 3);
        let cancelled: Vec<&str> = state
            .ordered_runs
            .iter()
            .filter(|r| r.status == "skipped" && r.summary == "工作流已取消")
            .map(|r| r.node_id.as_str())
            .collect();
        assert_eq!(cancelled, vec!["b", "c"]);
    }
}
