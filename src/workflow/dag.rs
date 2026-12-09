use super::cron::validate_cron_expr;
use super::nodes::NodeExecResult;
use crate::models::{WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy};
use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet, VecDeque};

// ============================================================================
// DAG Validation, Entry Resolution & Reachability
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeState {
    Pending,
    Active,
    Inactive,
}

impl EdgeState {
    pub(crate) fn for_outgoing(
        res: &NodeExecResult,
        on_error: WorkflowErrorPolicy,
        edge: &WorkflowEdge,
    ) -> Self {
        if res.run.status == "cancelled"
            || (res.run.status == "failed" && on_error == WorkflowErrorPolicy::Stop)
        {
            return Self::Inactive;
        }
        if res.run.kind != "condition" {
            return Self::Active;
        }
        let branch = res.run.branch_taken.as_deref().unwrap_or("false");
        if edge.source_port == branch || edge.source_port == "out" {
            Self::Active
        } else {
            Self::Inactive
        }
    }
}

pub(crate) struct WorkflowGraph {
    pub incoming: HashMap<String, Vec<WorkflowEdge>>,
    pub outgoing: HashMap<String, Vec<WorkflowEdge>>,
    pub entry_set: HashSet<String>,
    pub reachable: HashSet<String>,
}

fn validate_dag_nodes(wf: &WorkflowDefinition) -> Result<HashSet<&str>> {
    let mut ids: HashSet<&str> = HashSet::new();
    for n in &wf.nodes {
        if n.id.trim().is_empty() {
            bail!("工作流节点 ID 不能为空");
        }
        if !ids.insert(n.id.as_str()) {
            bail!("工作流存在重复节点 ID '{}'", n.id);
        }
        if n.kind != "trigger_cron" {
            continue;
        }
        let expr = n
            .config
            .get("cron")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if !expr.is_empty() {
            validate_cron_expr(expr)?;
        }
    }
    Ok(ids)
}

fn check_dag_acyclic(wf: &WorkflowDefinition, ids: &HashSet<&str>) -> Result<()> {
    let mut in_deg: HashMap<&str, usize> = wf.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &wf.edges {
        if e.source == e.target {
            bail!("节点 '{}' 不能连线到自身", e.source);
        }
        if !ids.contains(e.source.as_str()) || !ids.contains(e.target.as_str()) {
            bail!("存在指向不存在节点的连线 ({} -> {})", e.source, e.target);
        }
        adj.entry(e.source.as_str())
            .or_default()
            .push(e.target.as_str());
        *in_deg.entry(e.target.as_str()).or_insert(0) += 1;
    }

    let mut q: VecDeque<&str> = in_deg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut visited = 0usize;
    while let Some(u) = q.pop_front() {
        visited += 1;
        let Some(nexts) = adj.get(u) else {
            continue;
        };
        for &v in nexts {
            let Some(d) = in_deg.get_mut(v) else {
                continue;
            };
            *d = d.saturating_sub(1);
            if *d == 0 {
                q.push_back(v);
            }
        }
    }

    if visited != wf.nodes.len() {
        bail!("工作流画布存在循环连线（有环图），请先断开回环后再保存或执行");
    }
    Ok(())
}

pub fn validate_workflow_dag(wf: &WorkflowDefinition) -> Result<()> {
    let ids = validate_dag_nodes(wf)?;
    check_dag_acyclic(wf, &ids)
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
        .filter(|n| incoming.get(&n.id).map(|v| v.is_empty()).unwrap_or(true))
        .map(|n| n.id.clone())
        .collect()
}

fn compute_reachable(
    entries: &[String],
    outgoing: &HashMap<String, Vec<WorkflowEdge>>,
) -> HashSet<String> {
    let mut reachable: HashSet<String> = HashSet::new();
    let mut bfs: VecDeque<String> = entries.iter().cloned().collect();
    while let Some(u) = bfs.pop_front() {
        if !reachable.insert(u.clone()) {
            continue;
        }
        if let Some(outs) = outgoing.get(&u) {
            for e in outs {
                bfs.push_back(e.target.clone());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{WorkflowErrorPolicy, WorkflowNode};
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn test_dag_cycle_detection() {
        let mk_node = |id: &str| WorkflowNode {
            id: id.into(),
            kind: "delay".into(),
            label: id.into(),
            x: 0.0,
            y: 0.0,
            config: json!({"seconds": 0}),
            on_error: WorkflowErrorPolicy::Stop,
        };
        let cyclic = WorkflowDefinition {
            id: "w1".into(),
            name: "Cyclic".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "tok".into(),
            nodes: vec![mk_node("a"), mk_node("b")],
            edges: vec![
                WorkflowEdge {
                    id: "e1".into(),
                    source: "a".into(),
                    source_port: "out".into(),
                    target: "b".into(),
                },
                WorkflowEdge {
                    id: "e2".into(),
                    source: "b".into(),
                    source_port: "out".into(),
                    target: "a".into(),
                },
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        assert!(validate_workflow_dag(&cyclic).is_err());
    }
}
