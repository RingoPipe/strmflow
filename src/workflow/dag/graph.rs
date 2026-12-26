use super::edge_state::EdgeState;
use crate::models::{WorkflowDefinition, WorkflowEdge};
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) struct WorkflowGraph {
    pub incoming: HashMap<String, Vec<WorkflowEdge>>,
    pub outgoing: HashMap<String, Vec<WorkflowEdge>>,
    pub entry_set: HashSet<String>,
    pub reachable: HashSet<String>,
}

fn resolve_entry_nodes(
    wf: &WorkflowDefinition,
    node_ids: &HashSet<&str>,
    incoming: &HashMap<String, Vec<WorkflowEdge>>,
    entry_node_ids: Vec<String>,
) -> Vec<String> {
    let explicit: Vec<String> = entry_node_ids
        .into_iter()
        .filter(|id| node_ids.contains(id.as_str()))
        .collect();
    if !explicit.is_empty() {
        return explicit;
    }
    let manuals: Vec<String> = wf
        .nodes
        .iter()
        .filter(|n| n.kind == "trigger_manual")
        .map(|n| n.id.clone())
        .collect();
    if !manuals.is_empty() {
        return manuals;
    }
    wf.nodes
        .iter()
        .filter(|n| incoming.get(&n.id).is_none_or(Vec::is_empty))
        .map(|n| n.id.clone())
        .collect()
}

fn compute_reachable(
    entries: &[String],
    outgoing: &HashMap<String, Vec<WorkflowEdge>>,
) -> HashSet<String> {
    let mut reachable: HashSet<String> = HashSet::new();
    let mut bfs: VecDeque<String> = VecDeque::new();
    for entry in entries {
        if reachable.insert(entry.clone()) {
            bfs.push_back(entry.clone());
        }
    }
    while let Some(u) = bfs.pop_front() {
        if let Some(outs) = outgoing.get(&u) {
            for e in outs {
                if reachable.insert(e.target.clone()) {
                    bfs.push_back(e.target.clone());
                }
            }
        }
    }
    reachable
}

impl WorkflowGraph {
    pub(crate) fn build(wf: &WorkflowDefinition, entry_node_ids: Vec<String>) -> Self {
        let node_ids: HashSet<&str> = wf.nodes.iter().map(|n| n.id.as_str()).collect();
        let mut incoming: HashMap<String, Vec<WorkflowEdge>> = HashMap::new();
        let mut outgoing: HashMap<String, Vec<WorkflowEdge>> = HashMap::new();
        for e in &wf.edges {
            if !node_ids.contains(e.source.as_str()) || !node_ids.contains(e.target.as_str()) {
                continue;
            }
            incoming
                .entry(e.target.clone())
                .or_default()
                .push(e.clone());
            outgoing
                .entry(e.source.clone())
                .or_default()
                .push(e.clone());
        }
        let entries = resolve_entry_nodes(wf, &node_ids, &incoming, entry_node_ids);
        let reachable = compute_reachable(&entries, &outgoing);
        let entry_set: HashSet<String> = entries.into_iter().collect();
        Self {
            incoming,
            outgoing,
            entry_set,
            reachable,
        }
    }

    pub(crate) fn initial_edge_states(
        &self,
        wf: &WorkflowDefinition,
    ) -> HashMap<String, EdgeState> {
        wf.edges
            .iter()
            .map(|e| {
                let st = if self.reachable.contains(&e.source) {
                    EdgeState::Pending
                } else {
                    EdgeState::Inactive
                };
                (e.id.clone(), st)
            })
            .collect()
    }
}
