use super::finalize::{finalize_run_record, FinalizeRunInput};
use crate::engine::SyncCoordinator;
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use chrono::Utc;

/// Finalizes a pre-persisted async workflow run record as `cancelled` when shutdown
/// prevents the spawned task from entering `execute_workflow_inner`.
pub async fn cancel_prepersisted_run_record(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    run_id: String,
    trigger_source: &str,
    started_at: chrono::DateTime<Utc>,
) -> WorkflowRunRecord {
    finalize_run_record(
        coord,
        wf,
        FinalizeRunInput {
            run_id,
            trigger_source,
            started_at,
            duration_ms: 0,
            ordered_runs: Vec::new(),
            was_cancelled: true,
        },
    )
    .await
}

/// Finalizes a pre-persisted async workflow run record as `failed` when startup
/// validation or job reservation fails before node execution begins.
pub async fn fail_prepersisted_run_record(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    run_id: String,
    trigger_source: &str,
    started_at: chrono::DateTime<Utc>,
    reason: &str,
) -> WorkflowRunRecord {
    let elapsed_ms = (Utc::now() - started_at).num_milliseconds().max(0) as u128;
    crate::metrics::record_workflow_run("failed", elapsed_ms as f64 / 1000.0);
    let summary = format!("后台启动失败：{}", reason);
    let record = WorkflowRunRecord {
        id: run_id,
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: trigger_source.to_string(),
        status: "failed".to_string(),
        started_at,
        duration_ms: elapsed_ms,
        summary: summary.clone(),
        node_runs: Vec::new(),
    };
    let last_status = format!("failed: {}", summary);
    if let Err(err) = coord
        .db
        .finalize_workflow_run(&record, started_at, &last_status)
        .await
    {
        tracing::error!(
            workflow_id = %wf.id,
            workflow_name = %wf.name,
            run_id = %record.id,
            error = %err,
            "Failed to finalize failed pre-persisted workflow run record"
        );
        coord.emit_log(
            "ERROR",
            "Workflow",
            format!(
                "工作流 '{}' (run_id={}) 启动失败记录持久化失败：{}",
                wf.name, record.id, err
            ),
        );
    }
    record
}
