use super::super::cron::validate_cron_expr;
use crate::models::WorkflowDefinition;
use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet, VecDeque};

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
