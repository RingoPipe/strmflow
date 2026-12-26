use super::super::cron::validate_cron_expr;
use crate::models::WorkflowDefinition;
use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) const MAX_WORKFLOW_NODES: usize = 256;
pub(crate) const MAX_WORKFLOW_EDGES: usize = 1024;
pub(crate) const MAX_WORKFLOW_FAN_OUT: usize = 64;
pub(crate) const MAX_WORKFLOW_DEPTH: usize = 128;

fn validate_dag_nodes(wf: &WorkflowDefinition) -> Result<HashSet<&str>> {
    if wf.nodes.len() > MAX_WORKFLOW_NODES {
        bail!(
            "工作流节点数量 ({}) 超过安全上限 ({})",
            wf.nodes.len(),
            MAX_WORKFLOW_NODES
        );
    }
    let mut ids: HashSet<&str> = HashSet::with_capacity(wf.nodes.len());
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
    if wf.edges.len() > MAX_WORKFLOW_EDGES {
        bail!(
            "工作流连线数量 ({}) 超过安全上限 ({})",
            wf.edges.len(),
            MAX_WORKFLOW_EDGES
        );
    }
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
        let outs = adj.entry(e.source.as_str()).or_default();
        outs.push(e.target.as_str());
        if outs.len() > MAX_WORKFLOW_FAN_OUT {
            bail!(
                "节点 '{}' 出度连线数 ({}) 超过安全上限 ({})",
                e.source,
                outs.len(),
                MAX_WORKFLOW_FAN_OUT
            );
        }
        *in_deg.entry(e.target.as_str()).or_insert(0) += 1;
    }

    // Seed Kahn's queue in definition order for deterministic topological traversal and depth checks.
    let mut q: VecDeque<&str> = VecDeque::new();
    let mut depth: HashMap<&str, usize> = HashMap::with_capacity(wf.nodes.len());
    for n in &wf.nodes {
        let id = n.id.as_str();
        if in_deg.get(id).copied() == Some(0) {
            q.push_back(id);
            depth.insert(id, 1);
        }
    }
    let mut visited = 0usize;
    let mut max_depth = 0usize;
    while let Some(u) = q.pop_front() {
        visited += 1;
        let u_depth = depth.get(u).copied().unwrap_or(1);
        max_depth = max_depth.max(u_depth);
        if max_depth > MAX_WORKFLOW_DEPTH {
            bail!(
                "工作流最大执行深度 ({}) 超过安全上限 ({})",
                max_depth,
                MAX_WORKFLOW_DEPTH
            );
        }
        let Some(nexts) = adj.get(u) else {
            continue;
        };
        for &v in nexts {
            let next_depth = u_depth.saturating_add(1);
            let entry = depth.entry(v).or_insert(1);
            if next_depth > *entry {
                *entry = next_depth;
            }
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
