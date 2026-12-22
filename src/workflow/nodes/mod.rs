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

pub(crate) fn is_cooperative_engine_node(kind: &str) -> bool {
    #[cfg(test)]
    if kind == "test_coop_engine" {
        return true;
    }
    matches!(
        kind,
        "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync"
    )
}

pub(crate) fn resolve_node_timeout(node: &WorkflowNode) -> Option<Duration> {
    if let Some(secs) = node
        .config
        .get("timeout_secs")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        return Some(Duration::from_secs_f64(secs.min(86_400.0)));
    }

    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" | "condition"
        | "merge" => Some(Duration::from_secs(30)),
        "delay" => {
            let delay_secs = control::parse_delay_seconds(&node.config);
            Some(Duration::from_secs_f64(delay_secs + 5.0))
        }
        "http_request" | "rclone_refresh" | "emby_refresh" | "notify_message" => {
            Some(Duration::from_secs(120))
        }
        // Long-running engine nodes manage their own locks and background workers;
        // timeouts are strictly opt-in unless `timeout_secs` is explicitly configured.
        "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync" => None,
        #[cfg(test)]
        "test_coop_engine" => None,
        _ => Some(Duration::from_secs(60)),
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
        "drive_pull_tree" => Box::pin(drive::exec_drive_pull_tree(coord, cfg, ctrl)).await,
        "drive_incremental" => Box::pin(drive::exec_drive_incremental(coord, cfg, ctrl)).await,
        "drive_dedupe" => Box::pin(drive::exec_drive_dedupe(coord, cfg, ctrl)).await,
        "task_sync" => Box::pin(drive::exec_task_sync(coord, cfg, ctrl)).await,
        "rclone_refresh" => integrations::exec_rclone_refresh(coord, cfg).await,
        "emby_refresh" => integrations::exec_emby_refresh(coord, cfg).await,
        "notify_message" => {
            integrations::exec_notify_message(coord, wf_name, trigger_source, cfg, ctx).await
        }
        "http_request" => {
            integrations::exec_http_request(coord, wf_name, trigger_source, cfg, ctx).await
        }
        #[cfg(test)]
        "test_panic" => {
            let msg = cfg
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("simulated workflow node panic");
            panic!("{}", msg);
        }
        #[cfg(test)]
        "test_coop_engine" => {
            let drive_id = cfg
                .get("drive_id")
                .and_then(|v| v.as_str())
                .unwrap_or("test_coop_drive");
            let teardown_ms = cfg
                .get("teardown_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(100);
            let maint_lock = coord.maintenance_lock_for_drive(drive_id);
            let _maint_guard = maint_lock.lock().await;
            let child_ctrl = Arc::new(JobControl::new());
            ctrl.link_child(&child_ctrl);
            let worker_ctrl = Arc::clone(&child_ctrl);
            let worker = tokio::spawn(async move {
                worker_ctrl.cancelled().await;
                tokio::time::sleep(Duration::from_millis(teardown_ms)).await;
            });
            let _ = worker.await;
            drop(_maint_guard);
            Err(anyhow!("cooperative teardown completed"))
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
    } else if is_cooperative_engine_node(&node.kind) {
        // Never drop a long-running engine future mid-flight: link a per-node JobControl
        // to the workflow JobControl and cooperatively await full worker teardown so
        // drive/maintenance locks are never released while background workers still run.
        let node_ctrl = Arc::new(JobControl::new());
        ctrl.link_child(&node_ctrl);

        let mut dispatch_fut = Box::pin(dispatch_node(
            &coord,
            &wf_name,
            &trigger_source,
            &node,
            &ctx,
            &node_ctrl,
        ));

        let mut timed_out: Option<Duration> = None;
        let completed = if let Some(limit) = timeout_dur {
            let sleep = tokio::time::sleep(limit);
            tokio::pin!(sleep);
            tokio::select! {
                res = &mut dispatch_fut => res,
                _ = &mut sleep => {
                    timed_out = Some(limit);
                    node_ctrl.cancel();
                    dispatch_fut.await
                }
            }
        } else {
            dispatch_fut.await
        };

        if ctrl.is_cancelled() {
            NodeOutcome::Cancelled
        } else if let Some(limit) = timed_out {
            NodeOutcome::TimedOut(limit)
        } else {
            NodeOutcome::Completed(completed)
        }
    } else if let Some(limit) = timeout_dur {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => NodeOutcome::Cancelled,
            res = tokio::time::timeout(
                limit,
                Box::pin(dispatch_node(&coord, &wf_name, &trigger_source, &node, &ctx, &ctrl)),
            ) => match res {
                Ok(inner) => {
                    if ctrl.is_cancelled() {
                        NodeOutcome::Cancelled
                    } else {
                        NodeOutcome::Completed(inner)
                    }
                }
                Err(_) => NodeOutcome::TimedOut(limit),
            }
        }
    } else {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => NodeOutcome::Cancelled,
            inner = Box::pin(dispatch_node(&coord, &wf_name, &trigger_source, &node, &ctx, &ctrl)) => {
                if ctrl.is_cancelled() {
                    NodeOutcome::Cancelled
                } else {
                    NodeOutcome::Completed(inner)
                }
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
