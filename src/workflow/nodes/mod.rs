mod control;
mod drive;
mod integrations;
mod triggers;

#[cfg(test)]
mod tests_drive;
#[cfg(test)]
mod tests_integrations;

use super::template::UpstreamContext;
use crate::engine::SyncCoordinator;
use crate::models::{WorkflowNode, WorkflowNodeRun};
use anyhow::{anyhow, Result};
use std::time::Instant;

#[derive(Debug, Clone, Default)]
pub(crate) struct NodeExecOutput {
    pub summary: String,
    pub branch_taken: Option<String>,
    pub strm_created: usize,
    pub strm_deleted: usize,
    pub changed_count: usize,
    pub dedupe_found: usize,
}

impl NodeExecOutput {
    pub(crate) fn with_summary(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            ..Default::default()
        }
    }

    pub(crate) fn passthrough(
        summary: impl Into<String>,
        branch_taken: Option<String>,
        ctx: &UpstreamContext,
    ) -> Self {
        Self {
            summary: summary.into(),
            branch_taken,
            strm_created: ctx.strm_created,
            strm_deleted: ctx.strm_deleted,
            changed_count: ctx.changed_count,
            dedupe_found: ctx.dedupe_found,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NodeExecResult {
    pub run: WorkflowNodeRun,
    pub dedupe_found: usize,
}

async fn dispatch_node(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    node: &WorkflowNode,
    ctx: &UpstreamContext,
) -> Result<NodeExecOutput> {
    let cfg = &node.config;
    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" => {
            triggers::exec_trigger(node)
        }
        "condition" => control::exec_condition(cfg, ctx),
        "delay" => control::exec_delay(cfg, ctx).await,
        "merge" => control::exec_merge(ctx),
        "drive_pull_tree" => drive::exec_drive_pull_tree(coord, cfg).await,
        "drive_incremental" => drive::exec_drive_incremental(coord, cfg).await,
        "drive_dedupe" => drive::exec_drive_dedupe(coord, cfg).await,
        "task_sync" => drive::exec_task_sync(coord, cfg).await,
        "rclone_refresh" => integrations::exec_rclone_refresh(coord, cfg).await,
        "emby_refresh" => integrations::exec_emby_refresh(coord, cfg).await,
        "notify_message" => {
            integrations::exec_notify_message(coord, wf_name, trigger_source, cfg, ctx).await
        }
        "http_request" => {
            integrations::exec_http_request(coord, wf_name, trigger_source, cfg, ctx).await
        }
        other => Err(anyhow!("不支持的工作流节点类型 '{}'", other)),
    }
}

pub(crate) async fn execute_single_node(
    coord: SyncCoordinator,
    wf_name: String,
    trigger_source: String,
    node: WorkflowNode,
    ctx: UpstreamContext,
) -> NodeExecResult {
    let t0 = Instant::now();
    let res = dispatch_node(&coord, &wf_name, &trigger_source, &node, &ctx).await;
    let dur = t0.elapsed().as_millis();

    match res {
        Ok(out) => NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node.id,
                label: node.label,
                kind: node.kind,
                status: "success".to_string(),
                duration_ms: dur,
                summary: out.summary,
                error: None,
                branch_taken: out.branch_taken,
                strm_created: out.strm_created,
                strm_deleted: out.strm_deleted,
                changed_count: out.changed_count,
            },
            dedupe_found: out.dedupe_found,
        },
        Err(e) => NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node.id,
                label: node.label,
                kind: node.kind,
                status: "failed".to_string(),
                duration_ms: dur,
                summary: format!("执行失败: {}", e),
                error: Some(e.to_string()),
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            },
            dedupe_found: 0,
        },
    }
}
