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
        let Some(raw_cron) = n.config.get("cron") else {
            continue;
        };
        if raw_cron.is_null() {
            continue;
        }
        let Some(expr) = raw_cron.as_str() else {
            bail!("定时触发节点 '{}' 的 cron 配置必须是字符串", n.id);
        };
        let expr = expr.trim();
        if !expr.is_empty() {
            validate_cron_expr(expr)?;
        }
    }
    Ok(ids)
}

fn check_dag_acyclic(wf: &WorkflowDefinition, ids: &HashSet<&str>) -> Result<()> {
    let mut in_deg: HashMap<&str, usize> = wf.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut edge_ids: HashSet<&str> = HashSet::with_capacity(wf.edges.len());
    for e in &wf.edges {
        if e.id.trim().is_empty() {
            bail!("工作流连线 ID 不能为空 ({} -> {})", e.source, e.target);
        }
        if !edge_ids.insert(e.id.as_str()) {
            bail!("工作流存在重复连线 ID '{}'", e.id);
        }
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
