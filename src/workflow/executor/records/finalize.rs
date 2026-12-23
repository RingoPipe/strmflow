use super::summary::compute_final_status_and_summary;
use crate::engine::SyncCoordinator;
use crate::models::{WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord};
use chrono::Utc;

pub(in crate::workflow::executor) struct FinalizeRunInput<'a> {
    pub(in crate::workflow::executor) run_id: String,
    pub(in crate::workflow::executor) trigger_source: &'a str,
    pub(in crate::workflow::executor) started_at: chrono::DateTime<Utc>,
    pub(in crate::workflow::executor) duration_ms: u128,
    pub(in crate::workflow::executor) ordered_runs: Vec<WorkflowNodeRun>,
    pub(in crate::workflow::executor) was_cancelled: bool,
}

pub(in crate::workflow::executor) async fn finalize_run_record(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    input: FinalizeRunInput<'_>,
) -> WorkflowRunRecord {
    let FinalizeRunInput {
        run_id,
        trigger_source,
        started_at,
        duration_ms,
        ordered_runs,
        was_cancelled,
    } = input;

    let (status, summary) =
        compute_final_status_and_summary(&ordered_runs, duration_ms, was_cancelled);
    crate::metrics::record_workflow_run(&status, duration_ms as f64 / 1000.0);

    let record = WorkflowRunRecord {
        id: run_id,
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: trigger_source.to_string(),
        status: status.clone(),
        started_at,
        duration_ms,
        node_runs: ordered_runs,
        summary: summary.clone(),
    };
    let last_status = format!("{}: {}", status, summary);
    let persist_res = coord
        .db
        .finalize_workflow_run(&record, Utc::now(), &last_status)
        .await;
    let persist_failed = match persist_res {
        Ok(true) => false,
        Ok(false) => {
            tracing::debug!(
                workflow_id = %wf.id,
                workflow_name = %wf.name,
                run_id = %record.id,
                "Skipping workflow run finalization because parent workflow was deleted"
            );
            false
        }
        Err(err) => {
            tracing::error!(
                workflow_id = %wf.id,
                workflow_name = %wf.name,
                run_id = %record.id,
                error = %err,
                "Failed to persist workflow run record"
            );
            coord.emit_log(
                "ERROR",
                "Workflow",
                format!(
                    "工作流 '{}' (run_id={}) 执行记录持久化失败：{}",
                    wf.name, record.id, err
                ),
            );
            true
        }
    };
    coord.emit_log(
        if status == "success" && !persist_failed {
            "SUCCESS"
        } else {
            "WARN"
        },
        "Workflow",
        format!("工作流 '{}' 执行结束：{}", wf.name, summary),
    );
    record
}
