use super::dag::{validate_workflow_dag, EdgeState, WorkflowGraph};
use super::nodes::{execute_single_node, NodeExecResult};
use super::template::UpstreamContext;
use crate::engine::SyncCoordinator;
use crate::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun,
    WorkflowRunRecord,
};
use anyhow::{bail, Result};
use chrono::Utc;
use futures::future::join_all;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use uuid::Uuid;

struct WfRunGuard<'a> {
    coord: &'a SyncCoordinator,
    wf_id: String,
}

impl<'a> Drop for WfRunGuard<'a> {
    fn drop(&mut self) {
        self.coord.unmark_workflow_running(&self.wf_id);
    }
}

struct ExecState {
    edge_states: HashMap<String, EdgeState>,
    done_nodes: HashSet<String>,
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
            results_by_node: HashMap::new(),
            ordered_runs,
            completed_reachable: 0,
        }
    }

    fn collect_next_wave(
        &self,
        wf: &WorkflowDefinition,
        graph: &WorkflowGraph,
        trigger_payload: &Value,
    ) -> (Vec<(WorkflowNode, UpstreamContext)>, Vec<WorkflowNode>) {
        let mut ready_wave = Vec::new();
        let mut newly_skipped = Vec::new();
        for n in &wf.nodes {
            if self.done_nodes.contains(&n.id) {
                continue;
            }
            if graph.entry_set.contains(&n.id) {
                ready_wave.push((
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
                ready_wave.push((n.clone(), ctx));
            }
        }
        (ready_wave, newly_skipped)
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

    fn apply_wave_results(
        &mut self,
        wave_results: Vec<(NodeExecResult, WorkflowErrorPolicy)>,
        outgoing: &HashMap<String, Vec<WorkflowEdge>>,
    ) {
        for (res, on_error) in wave_results {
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

async fn finalize_run_record(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    started_at: chrono::DateTime<Utc>,
    duration_ms: u128,
    ordered_runs: Vec<WorkflowNodeRun>,
) -> WorkflowRunRecord {
    let failed_cnt = ordered_runs.iter().filter(|r| r.status == "failed").count();
    let success_cnt = ordered_runs.iter().filter(|r| r.status == "success").count();
    let skipped_cnt = ordered_runs.iter().filter(|r| r.status == "skipped").count();

    let status = if failed_cnt == 0 {
        "success"
    } else if success_cnt > 0 {
        "partial"
    } else {
        "failed"
    }
    .to_string();
    crate::metrics::record_workflow_run(&status, duration_ms as f64 / 1000.0);
    let summary = format!(
        "成功 {} / 失败 {} / 跳过 {}（{}ms）",
        success_cnt, failed_cnt, skipped_cnt, duration_ms
    );
    let record = WorkflowRunRecord {
        id: Uuid::new_v4().to_string(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: trigger_source.to_string(),
        status: status.clone(),
        started_at,
        duration_ms,
        node_runs: ordered_runs,
        summary: summary.clone(),
    };
    let rec_for_db = record.clone();
    let wf_id = wf.id.clone();
    let status_for_db = status.clone();
    let summary_for_db = summary.clone();
    let _ = coord
        .db
        .run_blocking_write(move |db| {
            let _ = db.append_workflow_run(&rec_for_db);
            if let Ok(Some(mut saved_wf)) = db.get_workflow(&wf_id) {
                saved_wf.last_run_at = Some(Utc::now());
                saved_wf.last_status = format!("{}: {}", status_for_db, summary_for_db);
                let _ = db.upsert_workflow(&saved_wf);
            }
            Ok(())
        })
        .await;
    coord.emit_log(
        if failed_cnt == 0 { "SUCCESS" } else { "WARN" },
        "Workflow",
        format!("工作流 '{}' 执行结束：{}", wf.name, summary),
    );
    record
}

pub async fn execute_workflow(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
) -> Result<WorkflowRunRecord> {
    validate_workflow_dag(wf)?;
    if !coord.try_mark_workflow_running(&wf.id) {
        bail!("工作流 '{}' 正在运行中，已跳过重复触发", wf.name);
    }
    let _wf_guard = WfRunGuard {
        coord,
        wf_id: wf.id.clone(),
    };
    let job_guard = coord.begin_job(
        "workflow",
        &wf.id,
        &wf.name,
        "工作流执行",
        &format!("触发来源：{}", trigger_source),
    );
    let job_id = job_guard.id().to_string();
    coord.emit_log(
        "INFO",
        "Workflow",
        format!("工作流 '{}' 开始执行（来源：{}）", wf.name, trigger_source),
    );

    let started_at = Utc::now();
    let t0 = Instant::now();
    let graph = WorkflowGraph::build(wf, entry_node_ids);
    let total_reachable = graph.reachable.len();
    let mut state = ExecState::new(wf, &graph);

    loop {
        let (ready_wave, newly_skipped) = state.collect_next_wave(wf, &graph, &trigger_payload);
        state.apply_skipped(&newly_skipped, &graph.outgoing);
        if ready_wave.is_empty() {
            if newly_skipped.is_empty() {
                break;
            }
            continue;
        }
        let wave_labels: Vec<String> = ready_wave.iter().map(|(n, _)| n.label.clone()).collect();
        coord.update_job_progress(
            &job_id,
            format!("正在执行：{}", wave_labels.join(" / ")),
            state.completed_reachable,
            Some(total_reachable),
        );
        let futs = ready_wave.into_iter().map(|(node, ctx)| {
            let (c, wn, ts) = (coord.clone(), wf.name.clone(), trigger_source.to_string());
            async move {
                let policy = node.on_error;
                (execute_single_node(c, wn, ts, node, ctx).await, policy)
            }
        });
        state.apply_wave_results(join_all(futs).await, &graph.outgoing);
    }

    Ok(finalize_run_record(
        coord,
        wf,
        trigger_source,
        started_at,
        t0.elapsed().as_millis(),
        state.ordered_runs,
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

/// Dispatches an internal event to all enabled workflows containing a matching `trigger_event` node.
/// Runs asynchronously and skips workflows that are already running to avoid recursion loops.
pub fn dispatch_internal_event(
    coord: SyncCoordinator,
    event_type: &str,
    drive_id: Option<String>,
    task_id: Option<String>,
    payload: Value,
) {
    let et = event_type.to_string();
    tokio::spawn(async move {
        let Ok(workflows) = coord.db.list_workflows().await else {
            return;
        };
        for wf in workflows.into_iter().filter(|w| w.enabled) {
            let matching_nodes: Vec<String> = wf
                .nodes
                .iter()
                .filter(|n| matches_event_trigger(n, &et, drive_id.as_deref(), task_id.as_deref()))
                .map(|n| n.id.clone())
                .collect();
            if matching_nodes.is_empty() {
                continue;
            }
            let (c, trigger_label, pl) = (coord.clone(), format!("Event:{}", et), payload.clone());
            tokio::spawn(async move {
                let _ = execute_workflow(&c, &wf, &trigger_label, matching_nodes, pl).await;
            });
        }
    });
}
