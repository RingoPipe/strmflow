use super::executor::{execute_workflow, log_background_workflow_error};
pub use crate::cron_expr::{cron_matches_local, validate_cron_expr};
use crate::engine::SyncCoordinator;
use crate::models::WorkflowDefinition;
use chrono::{DateTime, Local};
use serde_json::json;
use std::collections::HashMap;

fn collect_due_cron_nodes(
    wf: &WorkflowDefinition,
    now_local: &DateTime<Local>,
    minute_key: &str,
    fired_minutes: &mut HashMap<String, String>,
) -> Vec<String> {
    let mut due_nodes = Vec::new();
    for n in &wf.nodes {
        if n.kind != "trigger_cron" {
            continue;
        }
        let expr = n
            .config
            .get("cron")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if expr.is_empty() {
            continue;
        }
        let dedup_key = format!("{}:{}", wf.id, n.id);
        if fired_minutes.get(&dedup_key).map(|s| s.as_str()) == Some(minute_key) {
            continue;
        }
        if cron_matches_local(expr, now_local).unwrap_or(false) {
            fired_minutes.insert(dedup_key, minute_key.to_string());
            due_nodes.push(n.id.clone());
        }
    }
    due_nodes
}

/// Checks enabled Cron trigger nodes against current local minute using preloaded workflows,
/// firing each matching node at most once per minute without blocking Tokio worker threads.
pub fn tick_cron_workflows_with_loaded(
    coord: &SyncCoordinator,
    workflows: Vec<WorkflowDefinition>,
    fired_minutes: &mut HashMap<String, String>,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    tasks: &mut tokio::task::JoinSet<()>,
) {
    if *shutdown_rx.borrow() {
        return;
    }
    let now_local = Local::now();
    let minute_key = now_local.format("%Y-%m-%d %H:%M").to_string();

    let sem = coord.workflow_semaphore();
    for wf in workflows.into_iter().filter(|w| w.enabled) {
        if *shutdown_rx.borrow() {
            break;
        }
        let due_nodes = collect_due_cron_nodes(&wf, &now_local, &minute_key, fired_minutes);
        if due_nodes.is_empty() {
            continue;
        }
        let c = coord.clone();
        let mk = minute_key.clone();
        let sem = std::sync::Arc::clone(&sem);
        let mut rx = shutdown_rx.clone();
        tasks.spawn(async move {
            if *rx.borrow() || c.is_shutting_down() {
                return;
            }
            let _permit = tokio::select! {
                biased;
                _ = crate::engine::wait_for_shutdown(&mut rx) => return,
                res = sem.acquire_owned() => match res {
                    Ok(p) => p,
                    Err(_) => return,
                }
            };
            if *rx.borrow() || c.is_shutting_down() {
                return;
            }
            if let Err(err) = execute_workflow(
                &c,
                &wf,
                "CronSchedule",
                due_nodes,
                json!({ "scheduled_minute": mk }),
            )
            .await
            {
                log_background_workflow_error(&c, &wf.name, "CronSchedule", &err);
            }
        });
    }
}

/// Checks enabled Cron trigger nodes against current local minute, firing each matching node at most once per minute.
#[allow(dead_code)]
pub async fn tick_cron_workflows(
    coord: &SyncCoordinator,
    fired_minutes: &mut HashMap<String, String>,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    tasks: &mut tokio::task::JoinSet<()>,
) {
    if *shutdown_rx.borrow() {
        return;
    }
    let workflows = match coord.db.list_workflows().await {
        Ok(workflows) => workflows,
        Err(err) => {
            tracing::error!(
                error = %err,
                "Failed to load workflows for cron dispatch"
            );
            coord.emit_log(
                "ERROR",
                "Workflow",
                format!("定时调度加载工作流列表失败：{}", err),
            );
            return;
        }
    };
    tick_cron_workflows_with_loaded(coord, workflows, fired_minutes, shutdown_rx, tasks);
}
