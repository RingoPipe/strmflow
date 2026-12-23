use crate::engine::SyncCoordinator;
use crate::models::{WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord};
use chrono::Utc;

pub(in crate::workflow::executor) fn build_running_record(
    wf: &WorkflowDefinition,
    run_id: &str,
    trigger_source: &str,
    started_at: chrono::DateTime<Utc>,
    duration_ms: u128,
    node_runs: &[WorkflowNodeRun],
) -> WorkflowRunRecord {
    let summary = if node_runs.is_empty() {
        "工作流执行中".to_string()
    } else {
        format!("工作流执行中（已完成 {} 个节点）", node_runs.len())
    };
    WorkflowRunRecord {
        id: run_id.to_string(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: trigger_source.to_string(),
        status: "running".to_string(),
        started_at,
        duration_ms,
        node_runs: node_runs.to_vec(),
        summary,
    }
}

pub(in crate::workflow::executor) async fn checkpoint_run_record(
    coord: &SyncCoordinator,
    record: &WorkflowRunRecord,
    prune_history: bool,
) {
    if let Err(err) = coord
        .db
        .checkpoint_workflow_run(record, prune_history)
        .await
    {
        tracing::error!(
            workflow_id = %record.workflow_id,
            workflow_name = %record.workflow_name,
            run_id = %record.id,
            error = %err,
            "Failed to checkpoint running workflow record"
        );
    }
}
