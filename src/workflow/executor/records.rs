use crate::engine::SyncCoordinator;
use crate::models::{WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord};
use chrono::Utc;

pub(super) fn build_running_record(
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

pub(super) async fn checkpoint_run_record(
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

pub(super) struct FinalizeRunInput<'a> {
    pub(super) run_id: String,
    pub(super) trigger_source: &'a str,
    pub(super) started_at: chrono::DateTime<Utc>,
    pub(super) duration_ms: u128,
    pub(super) ordered_runs: Vec<WorkflowNodeRun>,
    pub(super) was_cancelled: bool,
}

pub(super) async fn finalize_run_record(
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
    let failed_cnt = ordered_runs.iter().filter(|r| r.status == "failed").count();
    let success_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "success")
        .count();
    let skipped_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "skipped")
        .count();
    let cancelled_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "cancelled")
        .count();

    let status = if was_cancelled || cancelled_cnt > 0 {
        "cancelled"
    } else if failed_cnt == 0 {
        "success"
    } else if success_cnt > 0 {
        "partial"
    } else {
        "failed"
    }
    .to_string();
    crate::metrics::record_workflow_run(&status, duration_ms as f64 / 1000.0);
    let summary = if status == "cancelled" {
        format!(
            "已取消（成功 {} / 失败 {} / 取消 {} / 跳过 {}，{}ms）",
            success_cnt, failed_cnt, cancelled_cnt, skipped_cnt, duration_ms
        )
    } else {
        format!(
            "成功 {} / 失败 {} / 跳过 {}（{}ms）",
            success_cnt, failed_cnt, skipped_cnt, duration_ms
        )
    };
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
    }
    record
}
