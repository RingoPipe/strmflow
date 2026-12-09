mod control;
mod drive;
mod integrations;
mod triggers;

#[cfg(test)]
mod tests_drive;
#[cfg(test)]
mod tests_integrations;

use super::template::UpstreamContext;
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::{WorkflowNode, WorkflowNodeRun};
use anyhow::{anyhow, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

pub(crate) fn resolve_node_timeout(node: &WorkflowNode) -> Duration {
    if let Some(secs) = node
        .config
        .get("timeout_secs")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        return Duration::from_secs_f64(secs.min(86_400.0));
    }

    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" | "condition"
        | "merge" => Duration::from_secs(30),
        "delay" => {
            let delay_secs = control::parse_delay_seconds(&node.config);
            Duration::from_secs_f64(delay_secs + 5.0)
        }
        "http_request" | "rclone_refresh" | "emby_refresh" | "notify_message" => {
            Duration::from_secs(120)
        }
        "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync" => {
            Duration::from_secs(3600)
        }
        _ => Duration::from_secs(60),
    }
}

async fn dispatch_node(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    node: &WorkflowNode,
    ctx: &UpstreamContext,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let cfg = &node.config;
    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" => {
            triggers::exec_trigger(node)
        }
        "condition" => control::exec_condition(cfg, ctx),
        "delay" => control::exec_delay(cfg, ctx, ctrl).await,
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

enum NodeOutcome {
    Completed(Result<NodeExecOutput>),
    TimedOut(Duration),
    Cancelled,
}

fn format_timeout_secs(dur: Duration) -> String {
    let secs = dur.as_secs_f64();
    if (secs - secs.round()).abs() < 1e-6 {
        format!("{}s", secs.round() as u64)
    } else {
        format!("{:.2}s", secs)
    }
}

pub(crate) async fn execute_single_node(
    coord: SyncCoordinator,
    wf_name: String,
    trigger_source: String,
    node: WorkflowNode,
    ctx: UpstreamContext,
    ctrl: Arc<JobControl>,
) -> NodeExecResult {
    let t0 = Instant::now();
    let timeout_dur = resolve_node_timeout(&node);

    let outcome = if ctrl.is_cancelled() {
        NodeOutcome::Cancelled
    } else {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => NodeOutcome::Cancelled,
            res = tokio::time::timeout(
                timeout_dur,
                dispatch_node(&coord, &wf_name, &trigger_source, &node, &ctx, &ctrl),
            ) => match res {
                Ok(inner) => {
                    if ctrl.is_cancelled() {
                        NodeOutcome::Cancelled
                    } else {
                        NodeOutcome::Completed(inner)
                    }
                }
                Err(_) => NodeOutcome::TimedOut(timeout_dur),
            }
        }
    };
    let dur = t0.elapsed().as_millis();

    match outcome {
        NodeOutcome::Completed(Ok(out)) => NodeExecResult {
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
        NodeOutcome::Completed(Err(e)) => NodeExecResult {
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
        NodeOutcome::TimedOut(limit) => {
            let msg = format!(
                "节点 '{}' 执行超时（timeout {}）",
                node.label,
                format_timeout_secs(limit)
            );
            NodeExecResult {
                run: WorkflowNodeRun {
                    node_id: node.id,
                    label: node.label,
                    kind: node.kind,
                    status: "failed".to_string(),
                    duration_ms: dur,
                    summary: format!("执行超时: {}", format_timeout_secs(limit)),
                    error: Some(msg),
                    branch_taken: None,
                    strm_created: 0,
                    strm_deleted: 0,
                    changed_count: 0,
                },
                dedupe_found: 0,
            }
        }
        NodeOutcome::Cancelled => NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node.id,
                label: node.label,
                kind: node.kind,
                status: "cancelled".to_string(),
                duration_ms: dur,
                summary: "已取消执行".to_string(),
                error: Some("工作流已取消".to_string()),
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            },
            dedupe_found: 0,
        },
    }
}
