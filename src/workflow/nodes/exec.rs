use super::super::template::UpstreamContext;
use super::dispatch::dispatch_node;
use super::policy::format_timeout_secs;
use super::{is_cooperative_engine_node, resolve_node_timeout, NodeExecOutput, NodeExecResult};
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::{WorkflowNode, WorkflowNodeRun};
use anyhow::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};

enum NodeOutcome {
    Completed(Result<NodeExecOutput>),
    TimedOut(Duration),
    Cancelled,
}

fn build_node_exec_result(node: WorkflowNode, dur: u128, outcome: NodeOutcome) -> NodeExecResult {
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
            let formatted_limit = format_timeout_secs(limit);
            let msg = format!(
                "节点 '{}' 执行超时（timeout {}）",
                node.label, formatted_limit
            );
            NodeExecResult {
                run: WorkflowNodeRun {
                    node_id: node.id,
                    label: node.label,
                    kind: node.kind,
                    status: "failed".to_string(),
                    duration_ms: dur,
                    summary: format!("执行超时: {}", formatted_limit),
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

    build_node_exec_result(node, dur, outcome)
}
