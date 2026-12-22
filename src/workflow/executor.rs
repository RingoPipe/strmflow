use super::dag::{validate_workflow_dag, EdgeState, WorkflowGraph};
use super::nodes::{execute_single_node, NodeExecResult};
use super::template::UpstreamContext;
use crate::engine::{SyncCoordinator, WorkflowRunGuard};
use crate::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun,
    WorkflowRunRecord,
};
use anyhow::{bail, Result};
use chrono::Utc;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use uuid::Uuid;

pub(crate) const DEFAULT_WORKFLOW_NODE_CONCURRENCY: usize = 8;

struct ExecState {
    edge_states: HashMap<String, EdgeState>,
    done_nodes: HashSet<String>,
    scheduled_nodes: HashSet<String>,
    results_by_node: HashMap<String, NodeExecResult>,
    ordered_runs: Vec<WorkflowNodeRun>,
    completed_reachable: usize,
}

impl ExecState {
    fn new(wf: &WorkflowDefinition, graph: &WorkflowGraph) -> Self {
        let mut done_nodes = HashSet::new();
        let mut ordered_runs = Vec::new();
        for n in &wf.nodes {
            if !graph.reachable.contains(&n.id) {
                done_nodes.insert(n.id.clone());
                ordered_runs.push(skipped_node_run(n, "不在本次触发分支路径上"));
            }
        }
        Self {
            edge_states: graph.initial_edge_states(wf),
            done_nodes,
            scheduled_nodes: HashSet::new(),
            results_by_node: HashMap::new(),
            ordered_runs,
            completed_reachable: 0,
        }
    }

    fn collect_ready_and_skipped(
        &mut self,
        wf: &WorkflowDefinition,
        graph: &WorkflowGraph,
        trigger_payload: &Value,
    ) -> Vec<(WorkflowNode, UpstreamContext)> {
        let mut newly_ready = Vec::new();
        loop {
            let mut newly_skipped = Vec::new();
            for n in &wf.nodes {
                if self.done_nodes.contains(&n.id) || self.scheduled_nodes.contains(&n.id) {
                    continue;
                }
                if graph.entry_set.contains(&n.id) {
                    self.scheduled_nodes.insert(n.id.clone());
                    newly_ready.push((
                        n.clone(),
                        UpstreamContext {
                            ok: true,
                            trigger_payload: trigger_payload.clone(),
                            ..Default::default()
                        },
                    ));
                    continue;
                }
                let inc = graph.incoming.get(&n.id).map(Vec::as_slice).unwrap_or(&[]);
                if inc
                    .iter()
                    .any(|e| self.edge_states.get(&e.id).copied() == Some(EdgeState::Pending))
                {
                    continue;
                }
                let active_parents: Vec<&WorkflowEdge> = inc
                    .iter()
                    .filter(|e| self.edge_states.get(&e.id).copied() == Some(EdgeState::Active))
                    .collect();
                if active_parents.is_empty() {
                    newly_skipped.push(n.clone());
                } else {
                    let ctx = UpstreamContext::aggregate(
                        &active_parents,
                        &self.results_by_node,
                        trigger_payload,
                    );
                    self.scheduled_nodes.insert(n.id.clone());
                    newly_ready.push((n.clone(), ctx));
                }
            }
            if newly_skipped.is_empty() {
                break;
            }
            self.apply_skipped(&newly_skipped, &graph.outgoing);
        }
        newly_ready
    }

    fn apply_skipped(
        &mut self,
        newly_skipped: &[WorkflowNode],
        outgoing: &HashMap<String, Vec<WorkflowEdge>>,
    ) {
        for sn in newly_skipped {
            self.done_nodes.insert(sn.id.clone());
            self.completed_reachable += 1;
            if let Some(outs) = outgoing.get(&sn.id) {
                for e in outs {
                    self.edge_states.insert(e.id.clone(), EdgeState::Inactive);
                }
            }
            self.ordered_runs
                .push(skipped_node_run(sn, "上游条件未命中或已中止"));
        }
    }

    fn apply_node_result(
        &mut self,
        res: NodeExecResult,
        on_error: WorkflowErrorPolicy,
        outgoing: &HashMap<String, Vec<WorkflowEdge>>,
    ) {
        let nid = res.run.node_id.clone();
        self.done_nodes.insert(nid.clone());
        self.completed_reachable += 1;
        if let Some(outs) = outgoing.get(&nid) {
            for e in outs {
                let st = EdgeState::for_outgoing(&res, on_error, e);
                self.edge_states.insert(e.id.clone(), st);
            }
        }
        self.ordered_runs.push(res.run.clone());
        self.results_by_node.insert(nid, res);
    }

    fn mark_remaining_cancelled_skipped(&mut self, wf: &WorkflowDefinition) {
        for n in &wf.nodes {
            if self.done_nodes.insert(n.id.clone()) {
                self.completed_reachable += 1;
                self.ordered_runs.push(skipped_node_run(n, "工作流已取消"));
            }
        }
    }
}

fn skipped_node_run(node: &WorkflowNode, summary: &str) -> WorkflowNodeRun {
    WorkflowNodeRun {
        node_id: node.id.clone(),
        label: node.label.clone(),
        kind: node.kind.clone(),
        status: "skipped".to_string(),
        duration_ms: 0,
        summary: summary.to_string(),
        error: None,
        branch_taken: None,
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
    }
}

fn build_running_record(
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

async fn checkpoint_run_record(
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

pub struct ReservedWorkflowRun {
    pub run_id: String,
    pub started_at: chrono::DateTime<Utc>,
    pub wf_guard: WorkflowRunGuard,
}

struct FinalizeRunInput<'a> {
    run_id: String,
    trigger_source: &'a str,
    started_at: chrono::DateTime<Utc>,
    duration_ms: u128,
    ordered_runs: Vec<WorkflowNodeRun>,
    was_cancelled: bool,
}

async fn finalize_run_record(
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

fn handle_join_result(
    join_res: std::result::Result<
        (
            tokio::task::Id,
            (String, NodeExecResult, WorkflowErrorPolicy),
        ),
        tokio::task::JoinError,
    >,
    inflight_tasks: &mut HashMap<tokio::task::Id, (WorkflowNode, Instant)>,
    active_labels: &mut HashMap<String, String>,
    state: &mut ExecState,
    outgoing: &HashMap<String, Vec<WorkflowEdge>>,
) {
    match join_res {
        Ok((task_id, (nid, res, policy))) => {
            inflight_tasks.remove(&task_id);
            active_labels.remove(&nid);
            state.apply_node_result(res, policy, outgoing);
        }
        Err(join_err) => {
            let task_id = join_err.id();
            if let Some((node, started)) = inflight_tasks.remove(&task_id) {
                active_labels.remove(&node.id);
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
                state.apply_node_result(res, node.on_error, outgoing);
            }
        }
    }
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
    let mut state = ExecState::new(wf, &graph);

    let initial_rec = build_running_record(
        wf,
        &run_id,
        trigger_source,
        started_at,
        0,
        &state.ordered_runs,
    );
    checkpoint_run_record(coord, &initial_rec, true).await;

    let node_sem = Arc::new(Semaphore::new(max_node_concurrency.max(1)));
    let mut ready_queue: VecDeque<(WorkflowNode, UpstreamContext)> = VecDeque::new();
    let mut join_set: JoinSet<(String, NodeExecResult, WorkflowErrorPolicy)> = JoinSet::new();
    let mut inflight_tasks: HashMap<tokio::task::Id, (WorkflowNode, Instant)> = HashMap::new();
    let mut active_labels: HashMap<String, String> = HashMap::new();

    loop {
        if ctrl.is_cancelled() {
            break;
        }

        for item in state.collect_ready_and_skipped(wf, &graph, &trigger_payload) {
            ready_queue.push_back(item);
        }

        if join_set.is_empty() && ready_queue.is_empty() {
            break;
        }

        if ctrl.is_paused() {
            coord.update_job_progress(
                &job_id,
                "工作流已暂停",
                state.completed_reachable,
                Some(total_reachable),
            );
            if join_set.is_empty() {
                if ctrl.wait_if_paused_or_cancelled().await {
                    break;
                }
                continue;
            }
            tokio::select! {
                biased;
                cancelled = ctrl.wait_if_paused_or_cancelled() => {
                    if cancelled {
                        break;
                    }
                }
                Some(join_res) = join_set.join_next_with_id() => {
                    handle_join_result(
                        join_res,
                        &mut inflight_tasks,
                        &mut active_labels,
                        &mut state,
                        &graph.outgoing,
                    );
                    let cp = build_running_record(
                        wf,
                        &run_id,
                        trigger_source,
                        started_at,
                        t0.elapsed().as_millis(),
                        &state.ordered_runs,
                    );
                    checkpoint_run_record(coord, &cp, false).await;
                }
            }
            continue;
        }

        let mut spawned_any = false;
        while !ready_queue.is_empty() {
            if ctrl.is_cancelled() || ctrl.is_paused() {
                break;
            }
            let Ok(permit) = Arc::clone(&node_sem).try_acquire_owned() else {
                break;
            };
            let (node, ctx) = ready_queue.pop_front().unwrap();
            let node_meta = node.clone();
            let node_started = Instant::now();
            let nid = node.id.clone();
            let nlabel = node.label.clone();
            let policy = node.on_error;
            let (c, wn, ts, node_ctrl) = (
                coord.clone(),
                wf.name.clone(),
                trigger_source.to_string(),
                Arc::clone(&ctrl),
            );
            active_labels.insert(nid.clone(), nlabel);
            let handle = join_set.spawn(async move {
                let res = execute_single_node(c, wn, ts, node, ctx, node_ctrl).await;
                drop(permit);
                (nid, res, policy)
            });
            inflight_tasks.insert(handle.id(), (node_meta, node_started));
            spawned_any = true;
        }

        if spawned_any && !active_labels.is_empty() {
            let labels: Vec<&str> = active_labels.values().map(String::as_str).collect();
            coord.update_job_progress(
                &job_id,
                format!("正在执行：{}", labels.join(" / ")),
                state.completed_reachable,
                Some(total_reachable),
            );
        }

        if ctrl.is_cancelled() {
            break;
        }
        if ctrl.is_paused() {
            continue;
        }

        if join_set.is_empty() {
            if ready_queue.is_empty() {
                break;
            }
            continue;
        }

        tokio::select! {
            biased;
            _ = ctrl.cancelled() => {
                break;
            }
            Some(join_res) = join_set.join_next_with_id() => {
                handle_join_result(
                    join_res,
                    &mut inflight_tasks,
                    &mut active_labels,
                    &mut state,
                    &graph.outgoing,
                );
                let cp = build_running_record(
                    wf,
                    &run_id,
                    trigger_source,
                    started_at,
                    t0.elapsed().as_millis(),
                    &state.ordered_runs,
                );
                checkpoint_run_record(coord, &cp, false).await;
                if !active_labels.is_empty() {
                    let labels: Vec<&str> = active_labels.values().map(String::as_str).collect();
                    coord.update_job_progress(
                        &job_id,
                        format!("正在执行：{}", labels.join(" / ")),
                        state.completed_reachable,
                        Some(total_reachable),
                    );
                }
            }
        }
    }

    let was_cancelled = ctrl.is_cancelled();
    if was_cancelled {
        while let Some(join_res) = join_set.join_next_with_id().await {
            handle_join_result(
                join_res,
                &mut inflight_tasks,
                &mut active_labels,
                &mut state,
                &graph.outgoing,
            );
            let cp = build_running_record(
                wf,
                &run_id,
                trigger_source,
                started_at,
                t0.elapsed().as_millis(),
                &state.ordered_runs,
            );
            checkpoint_run_record(coord, &cp, false).await;
        }
        state.mark_remaining_cancelled_skipped(wf);
    }

    Ok(finalize_run_record(
        coord,
        wf,
        FinalizeRunInput {
            run_id,
            trigger_source,
            started_at,
            duration_ms: t0.elapsed().as_millis(),
            ordered_runs: state.ordered_runs,
            was_cancelled,
        },
    )
    .await)
}

fn matches_optional_filter(cfg: &Value, key: &str, expected: Option<&str>) -> bool {
    let Some(exp) = expected else {
        return true;
    };
    let filter_val = cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
    filter_val.is_empty() || filter_val == exp
}

fn matches_event_trigger(
    node: &WorkflowNode,
    event_type: &str,
    drive_id: Option<&str>,
    task_id: Option<&str>,
) -> bool {
    if node.kind != "trigger_event" {
        return false;
    }
    let cfg_et = node
        .config
        .get("event_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    cfg_et == event_type
        && matches_optional_filter(&node.config, "drive_id", drive_id)
        && matches_optional_filter(&node.config, "task_id", task_id)
}

pub(super) fn is_expected_dispatch_skip(coord: &SyncCoordinator, err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    coord.is_shutting_down()
        || msg.contains("正在运行中，已跳过重复触发")
        || msg.contains("服务正在关闭")
}

pub(super) fn log_background_workflow_error(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    err: &anyhow::Error,
) {
    if is_expected_dispatch_skip(coord, err) {
        tracing::debug!(
            workflow_name = %wf_name,
            trigger_source = %trigger_source,
            error = %err,
            "Skipping expected background workflow rejection"
        );
        return;
    }
    tracing::error!(
        workflow_name = %wf_name,
        trigger_source = %trigger_source,
        error = %err,
        "Background workflow execution failed"
    );
    coord.emit_log(
        "ERROR",
        "Workflow",
        format!(
            "工作流 '{}' ({}) 触发执行失败：{}",
            wf_name, trigger_source, err
        ),
    );
}

/// Dispatches an internal event to all enabled workflows containing a matching `trigger_event` node.
/// Runs asynchronously and skips workflows that are already running to avoid recursion loops.
pub fn dispatch_internal_event(
    coord: SyncCoordinator,
    event_type: &str,
    drive_id: Option<String>,
    task_id: Option<String>,
    payload: Value,
) {
    if coord.is_shutting_down() {
        return;
    }
    let et = event_type.to_string();
    let coord_bg = coord.clone();
    let _ = coord.spawn_background_task(async move {
        let shutdown_rx = coord_bg.shutdown_rx();
        if *shutdown_rx.borrow() {
            return;
        }
        let workflows = match coord_bg.db.list_workflows().await {
            Ok(workflows) => workflows,
            Err(err) => {
                tracing::error!(
                    event_type = %et,
                    error = %err,
                    "Failed to load workflows for internal event dispatch"
                );
                crate::metrics::record_background_error("workflow_event", "list_workflows");
                coord_bg.emit_log(
                    "ERROR",
                    "Workflow",
                    format!("内部事件 '{}' 加载工作流列表失败：{}", et, err),
                );
                return;
            }
        };
        if *shutdown_rx.borrow() {
            return;
        }
        let sem = coord_bg.workflow_semaphore();
        let mut wf_tasks = tokio::task::JoinSet::new();
        for wf in workflows.into_iter().filter(|w| w.enabled) {
            if *shutdown_rx.borrow() {
                break;
            }
            let matching_nodes: Vec<String> = wf
                .nodes
                .iter()
                .filter(|n| matches_event_trigger(n, &et, drive_id.as_deref(), task_id.as_deref()))
                .map(|n| n.id.clone())
                .collect();
            if matching_nodes.is_empty() {
                continue;
            }
            let (c, trigger_label, pl, sem, mut rx) = (
                coord_bg.clone(),
                format!("Event:{}", et),
                payload.clone(),
                Arc::clone(&sem),
                shutdown_rx.clone(),
            );
            wf_tasks.spawn(async move {
                if *rx.borrow() {
                    return;
                }
                let _permit = tokio::select! {
                    biased;
                    _ = crate::engine::wait_for_shutdown(&mut rx) => return,
                    res = sem.acquire_owned() => match res {
                        Ok(permit) => permit,
                        Err(_) => return,
                    }
                };
                if *rx.borrow() {
                    return;
                }
                if let Err(err) =
                    execute_workflow(&c, &wf, &trigger_label, matching_nodes, pl).await
                {
                    log_background_workflow_error(&c, &wf.name, &trigger_label, &err);
                }
            });
        }
        while let Some(res) = wf_tasks.join_next().await {
            crate::metrics::record_join_result("workflow_event", res, Some(&coord_bg));
        }
    });
}
