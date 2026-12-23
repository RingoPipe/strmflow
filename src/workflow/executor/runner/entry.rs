use super::super::records::{finalize_run_record, FinalizeRunInput};
use super::super::state::ExecState;
use super::super::DEFAULT_WORKFLOW_NODE_CONCURRENCY;
use super::run_loop::RunLoop;
use crate::engine::{SyncCoordinator, WorkflowRunGuard};
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use crate::workflow::dag::{validate_workflow_dag, WorkflowGraph};
use anyhow::{bail, Result};
use chrono::Utc;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use uuid::Uuid;

pub struct ReservedWorkflowRun {
    pub run_id: String,
    pub started_at: chrono::DateTime<Utc>,
    pub wf_guard: WorkflowRunGuard,
}

/// Executes a workflow DAG and persists the resulting run record.
///
/// Callers must already hold a permit from `coord.workflow_semaphore()` for the duration of the
/// run; this function does not acquire it internally to avoid deadlocking cron and event callers.
pub async fn execute_workflow(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
) -> Result<WorkflowRunRecord> {
    execute_workflow_with_node_concurrency(
        coord,
        wf,
        trigger_source,
        entry_node_ids,
        trigger_payload,
        DEFAULT_WORKFLOW_NODE_CONCURRENCY,
    )
    .await
}

/// Executes a workflow DAG using a pre-reserved running guard and authoritative run ID.
///
/// Callers must already hold a permit from `coord.workflow_semaphore()` and a `WorkflowRunGuard`
/// from `coord.try_reserve_workflow_run(&wf.id)` for the duration of the run.
pub async fn execute_reserved_workflow(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
    run_id: String,
    wf_guard: WorkflowRunGuard,
) -> Result<WorkflowRunRecord> {
    execute_reserved_workflow_with_started_at(
        coord,
        wf,
        trigger_source,
        entry_node_ids,
        trigger_payload,
        ReservedWorkflowRun {
            run_id,
            started_at: Utc::now(),
            wf_guard,
        },
    )
    .await
}

pub async fn execute_reserved_workflow_with_started_at(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
    reserved: ReservedWorkflowRun,
) -> Result<WorkflowRunRecord> {
    execute_workflow_inner(
        coord,
        wf,
        trigger_source,
        entry_node_ids,
        trigger_payload,
        DEFAULT_WORKFLOW_NODE_CONCURRENCY,
        reserved,
    )
    .await
}

pub(crate) async fn execute_workflow_with_node_concurrency(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
    max_node_concurrency: usize,
) -> Result<WorkflowRunRecord> {
    validate_workflow_dag(wf)?;
    let Some(wf_guard) = coord.try_reserve_workflow_run(&wf.id) else {
        bail!("工作流 '{}' 正在运行中，已跳过重复触发", wf.name);
    };
    execute_workflow_inner(
        coord,
        wf,
        trigger_source,
        entry_node_ids,
        trigger_payload,
        max_node_concurrency,
        ReservedWorkflowRun {
            run_id: Uuid::new_v4().to_string(),
            started_at: Utc::now(),
            wf_guard,
        },
    )
    .await
}

async fn execute_workflow_inner(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
    max_node_concurrency: usize,
    reserved: ReservedWorkflowRun,
) -> Result<WorkflowRunRecord> {
    let ReservedWorkflowRun {
        run_id,
        started_at,
        wf_guard: _wf_guard,
    } = reserved;
    validate_workflow_dag(wf)?;
    let Some(job_guard) = coord.try_begin_unique_job(
        "workflow",
        &wf.id,
        &wf.name,
        "工作流执行",
        &format!("触发来源：{}", trigger_source),
    ) else {
        if coord.is_shutting_down() {
            bail!("服务正在关闭，已拒绝启动工作流 '{}'", wf.name);
        }
        bail!("工作流 '{}' 正在运行中，已跳过重复触发", wf.name);
    };
    let job_id = job_guard.id().to_string();
    let ctrl = job_guard.control();
    coord.emit_log(
        "INFO",
        "Workflow",
        format!("工作流 '{}' 开始执行（来源：{}）", wf.name, trigger_source),
    );

    let t0 = Instant::now();
    let graph = WorkflowGraph::build(wf, entry_node_ids);
    let total_reachable = graph.reachable.len();
    let state = ExecState::new(wf, &graph);

    let mut runner = RunLoop {
        coord,
        wf,
        run_id: &run_id,
        trigger_source,
        started_at,
        t0,
        job_id: &job_id,
        ctrl: &ctrl,
        graph,
        total_reachable,
        state,
        node_sem: Arc::new(Semaphore::new(max_node_concurrency.max(1))),
        ready_queue: VecDeque::new(),
        join_set: JoinSet::new(),
        inflight_tasks: HashMap::new(),
        active_labels: HashMap::new(),
    };
    let was_cancelled = runner.run(&trigger_payload).await;
    let ordered_runs = runner.state.ordered_runs;

    Ok(finalize_run_record(
        coord,
        wf,
        FinalizeRunInput {
            run_id,
            trigger_source,
            started_at,
            duration_ms: t0.elapsed().as_millis(),
            ordered_runs,
            was_cancelled,
        },
    )
    .await)
}
