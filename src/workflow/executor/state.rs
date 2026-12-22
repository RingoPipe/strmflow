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
                let inc = graph.incoming.get(&n.id).map(Vec::as_slice).unwrap_or(&[]);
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
