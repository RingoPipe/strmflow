use super::records::{
    build_running_record, checkpoint_run_record, finalize_run_record, FinalizeRunInput,
};
use super::state::ExecState;
use super::DEFAULT_WORKFLOW_NODE_CONCURRENCY;
use crate::engine::{JobControl, SyncCoordinator, WorkflowRunGuard};
use crate::models::{
    WorkflowDefinition, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun, WorkflowRunRecord,
};
use crate::workflow::dag::{validate_workflow_dag, WorkflowGraph};
use crate::workflow::nodes::{execute_single_node, NodeExecResult};
use crate::workflow::template::UpstreamContext;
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

type NodeJoinOutput = (String, NodeExecResult, WorkflowErrorPolicy);
type NodeJoinResult =
    std::result::Result<(tokio::task::Id, NodeJoinOutput), tokio::task::JoinError>;

struct RunLoop<'a> {
    coord: &'a SyncCoordinator,
    wf: &'a WorkflowDefinition,
    run_id: &'a str,
    trigger_source: &'a str,
    started_at: chrono::DateTime<Utc>,
    t0: Instant,
    job_id: &'a str,
    ctrl: &'a Arc<JobControl>,
    graph: WorkflowGraph,
    total_reachable: usize,
    state: ExecState,
    node_sem: Arc<Semaphore>,
    ready_queue: VecDeque<(WorkflowNode, UpstreamContext)>,
    join_set: JoinSet<NodeJoinOutput>,
    inflight_tasks: HashMap<tokio::task::Id, (WorkflowNode, Instant)>,
    active_labels: HashMap<String, String>,
}

impl<'a> RunLoop<'a> {
    async fn run(&mut self, trigger_payload: &Value) -> bool {
        self.checkpoint(true).await;

        loop {
            if self.ctrl.is_cancelled() {
                break;
            }

            for item in self
                .state
                .collect_ready_and_skipped(self.wf, &self.graph, trigger_payload)
            {
                self.ready_queue.push_back(item);
            }

            if self.join_set.is_empty() && self.ready_queue.is_empty() {
                break;
            }

            if self.ctrl.is_paused() {
                if self.wait_while_paused().await {
                    break;
                }
                continue;
            }

            self.spawn_ready_nodes();

            if self.ctrl.is_cancelled() {
                break;
            }
            if self.ctrl.is_paused() {
                continue;
            }

            if self.join_set.is_empty() {
                if self.ready_queue.is_empty() {
                    break;
                }
                continue;
            }

            if self.wait_next_event().await {
                break;
            }
        }

        let was_cancelled = self.ctrl.is_cancelled();
        if was_cancelled {
            self.drain_cancelled_tasks().await;
            self.state.mark_remaining_cancelled_skipped(self.wf);
        }
        was_cancelled
    }

    async fn checkpoint(&self, prune_history: bool) {
        let duration_ms = if prune_history {
            0
        } else {
            self.t0.elapsed().as_millis()
        };
        let record = build_running_record(
            self.wf,
            self.run_id,
            self.trigger_source,
            self.started_at,
            duration_ms,
            &self.state.ordered_runs,
        );
        checkpoint_run_record(self.coord, &record, prune_history).await;
    }

    fn update_active_progress(&self) {
        if !self.active_labels.is_empty() {
            let labels: Vec<&str> = self.active_labels.values().map(String::as_str).collect();
            self.coord.update_job_progress(
                self.job_id,
                format!("正在执行：{}", labels.join(" / ")),
                self.state.completed_reachable,
                Some(self.total_reachable),
            );
        }
    }

    fn handle_join_result(&mut self, join_res: NodeJoinResult) {
        match join_res {
            Ok((task_id, (nid, res, policy))) => {
                self.inflight_tasks.remove(&task_id);
                self.active_labels.remove(&nid);
                self.state
                    .apply_node_result(res, policy, &self.graph.outgoing);
            }
            Err(join_err) => {
                let task_id = join_err.id();
                if let Some((node, started)) = self.inflight_tasks.remove(&task_id) {
                    self.active_labels.remove(&node.id);
                    let err_msg = if join_err.is_panic() {
                        format!("节点 '{}' 执行发生 panic: {}", node.label, join_err)
                    } else {
                        format!("节点 '{}' 执行任务异常中止: {}", node.label, join_err)
                    };
                    let res = NodeExecResult {
                        run: WorkflowNodeRun {
                            node_id: node.id,
                            label: node.label,
                            kind: node.kind,
                            status: "failed".to_string(),
                            duration_ms: started.elapsed().as_millis(),
                            summary: format!("执行异常: {}", err_msg),
                            error: Some(err_msg),
                            branch_taken: None,
                            strm_created: 0,
                            strm_deleted: 0,
                            changed_count: 0,
                        },
                        dedupe_found: 0,
                    };
                    self.state
                        .apply_node_result(res, node.on_error, &self.graph.outgoing);
                }
            }
        }
    }

    async fn handle_join_and_checkpoint(&mut self, join_res: NodeJoinResult) {
        self.handle_join_result(join_res);
        self.checkpoint(false).await;
    }

    async fn wait_while_paused(&mut self) -> bool {
        self.coord.update_job_progress(
            self.job_id,
            "工作流已暂停",
            self.state.completed_reachable,
            Some(self.total_reachable),
        );
        if self.join_set.is_empty() {
            return self.ctrl.wait_if_paused_or_cancelled().await;
        }
        tokio::select! {
            biased;
            cancelled = self.ctrl.wait_if_paused_or_cancelled() => cancelled,
            Some(join_res) = self.join_set.join_next_with_id() => {
                self.handle_join_and_checkpoint(join_res).await;
                false
            }
        }
    }

    fn spawn_ready_nodes(&mut self) {
        let mut spawned_any = false;
        while !self.ready_queue.is_empty() {
            if self.ctrl.is_cancelled() || self.ctrl.is_paused() {
                break;
            }
            let Ok(permit) = Arc::clone(&self.node_sem).try_acquire_owned() else {
                break;
            };
            let (node, ctx) = self.ready_queue.pop_front().unwrap();
            let node_meta = node.clone();
            let node_started = Instant::now();
            let nid = node.id.clone();
            let nlabel = node.label.clone();
            let policy = node.on_error;
            let (c, wn, ts, node_ctrl) = (
                self.coord.clone(),
                self.wf.name.clone(),
                self.trigger_source.to_string(),
                Arc::clone(self.ctrl),
            );
            self.active_labels.insert(nid.clone(), nlabel);
            let handle = self.join_set.spawn(async move {
                let res = execute_single_node(c, wn, ts, node, ctx, node_ctrl).await;
                drop(permit);
                (nid, res, policy)
            });
            self.inflight_tasks
                .insert(handle.id(), (node_meta, node_started));
            spawned_any = true;
        }
        if spawned_any {
            self.update_active_progress();
        }
    }

    async fn wait_next_event(&mut self) -> bool {
        tokio::select! {
            biased;
            _ = self.ctrl.cancelled() => true,
            Some(join_res) = self.join_set.join_next_with_id() => {
                self.handle_join_and_checkpoint(join_res).await;
                self.update_active_progress();
                false
            }
        }
    }

    async fn drain_cancelled_tasks(&mut self) {
        while let Some(join_res) = self.join_set.join_next_with_id().await {
            self.handle_join_and_checkpoint(join_res).await;
        }
    }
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
