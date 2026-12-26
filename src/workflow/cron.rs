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
        if fired_minutes.get(&dedup_key).map(String::as_str) == Some(minute_key) {
            continue;
        }
        if cron_matches_local(expr, now_local).unwrap_or(false) {
            fired_minutes.insert(dedup_key, minute_key.to_string());
            due_nodes.push(n.id.clone());
        }
    }
    due_nodes
}

fn tick_cron_workflows_at(
    coord: &SyncCoordinator,
    workflows: Vec<WorkflowDefinition>,
    fired_minutes: &mut HashMap<String, String>,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    tasks: &mut tokio::task::JoinSet<()>,
    now_local: DateTime<Local>,
) {
    if *shutdown_rx.borrow() {
        return;
    }
    let minute_key = now_local.format("%Y-%m-%d %H:%M").to_string();
    // Evict entries from prior minutes so deleted or edited workflows cannot grow the map unboundedly.
    fired_minutes.retain(|_, last_minute| last_minute == &minute_key);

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

/// Checks enabled Cron trigger nodes against current local minute using preloaded workflows,
/// firing each matching node at most once per minute without blocking Tokio worker threads.
pub fn tick_cron_workflows_with_loaded(
    coord: &SyncCoordinator,
    workflows: Vec<WorkflowDefinition>,
    fired_minutes: &mut HashMap<String, String>,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    tasks: &mut tokio::task::JoinSet<()>,
) {
    tick_cron_workflows_at(
        coord,
        workflows,
        fired_minutes,
        shutdown_rx,
        tasks,
        Local::now(),
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{WorkflowErrorPolicy, WorkflowNode};
    use chrono::{TimeZone, Utc};

    fn make_cron_node(id: &str, kind: &str, config: serde_json::Value) -> WorkflowNode {
        WorkflowNode {
            id: id.into(),
            kind: kind.into(),
            label: id.into(),
            x: 0.0,
            y: 0.0,
            config,
            on_error: WorkflowErrorPolicy::Stop,
        }
    }

    fn make_workflow(id: &str, nodes: Vec<WorkflowNode>) -> WorkflowDefinition {
        WorkflowDefinition {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes,
            edges: Vec::new(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        }
    }

    #[test]
    fn collect_due_cron_nodes_filters_dedups_and_advances_across_minutes() {
        let wf = make_workflow(
            "wf_cron",
            vec![
                make_cron_node("manual", "trigger_manual", json!({"cron": "* * * * *"})),
                make_cron_node("empty_expr", "trigger_cron", json!({"cron": "   "})),
                make_cron_node("missing_expr", "trigger_cron", json!({})),
                make_cron_node(
                    "invalid_expr",
                    "trigger_cron",
                    json!({"cron": "not a cron"}),
                ),
                make_cron_node("every_min", "trigger_cron", json!({"cron": "* * * * *"})),
                make_cron_node(
                    "quarter_hour",
                    "trigger_cron",
                    json!({"cron": " 15 10 * * * "}),
                ),
            ],
        );

        let dt_1015 = Local.with_ymd_and_hms(2026, 5, 10, 10, 15, 0).unwrap();
        let mut fired = HashMap::new();

        let first = collect_due_cron_nodes(&wf, &dt_1015, "2026-05-10 10:15", &mut fired);
        assert_eq!(
            first,
            vec!["every_min".to_string(), "quarter_hour".to_string()]
        );
        assert_eq!(
            fired.get("wf_cron:every_min").map(String::as_str),
            Some("2026-05-10 10:15")
        );
        assert_eq!(
            fired.get("wf_cron:quarter_hour").map(String::as_str),
            Some("2026-05-10 10:15")
        );
        assert!(!fired.contains_key("wf_cron:invalid_expr"));
        assert!(!fired.contains_key("wf_cron:empty_expr"));
        assert!(!fired.contains_key("wf_cron:manual"));

        // Re-running within the same minute must deduplicate all already-fired nodes.
        let dup = collect_due_cron_nodes(&wf, &dt_1015, "2026-05-10 10:15", &mut fired);
        assert!(dup.is_empty());

        // Advancing to the next minute re-fires only matching nodes.
        let dt_1016 = Local.with_ymd_and_hms(2026, 5, 10, 10, 16, 0).unwrap();
        let next = collect_due_cron_nodes(&wf, &dt_1016, "2026-05-10 10:16", &mut fired);
        assert_eq!(next, vec!["every_min".to_string()]);
        assert_eq!(
            fired.get("wf_cron:every_min").map(String::as_str),
            Some("2026-05-10 10:16")
        );
        assert_eq!(
            fired.get("wf_cron:quarter_hour").map(String::as_str),
            Some("2026-05-10 10:15")
        );
    }

    #[tokio::test]
    async fn tick_cron_workflows_at_prunes_stale_minutes_skips_disabled_and_respects_shutdown() {
        use crate::db::Database;
        use crate::gdrive::GoogleDriveHub;
        use crate::integrations::IntegrationDispatcher;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("cron_tick.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let wf_enabled = make_workflow(
            "wf_enabled",
            vec![make_cron_node(
                "ny",
                "trigger_cron",
                json!({"cron": "0 0 1 1 *"}),
            )],
        );
        let mut wf_disabled = make_workflow(
            "wf_disabled",
            vec![make_cron_node(
                "any",
                "trigger_cron",
                json!({"cron": "* * * * *"}),
            )],
        );
        wf_disabled.enabled = false;
        db.upsert_workflow(&wf_enabled).await.unwrap();
        db.upsert_workflow(&wf_disabled).await.unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut tasks = tokio::task::JoinSet::new();
        let mut fired = HashMap::new();
        fired.insert(
            "deleted_wf:old_node".to_string(),
            "2025-12-31 23:59".to_string(),
        );

        // Year-start boundary fires only enabled matching workflow and prunes prior-minute entries.
        let jan1 = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        tick_cron_workflows_at(
            &coord,
            vec![wf_enabled.clone(), wf_disabled.clone()],
            &mut fired,
            &shutdown_rx,
            &mut tasks,
            jan1,
        );
        while tasks.join_next().await.is_some() {}

        assert!(!fired.contains_key("deleted_wf:old_node"));
        assert_eq!(
            fired.get("wf_enabled:ny").map(String::as_str),
            Some("2026-01-01 00:00")
        );
        assert!(!fired.contains_key("wf_disabled:any"));
        assert_eq!(
            db.list_workflow_runs("wf_enabled", 5).await.unwrap().len(),
            1
        );
        assert!(db
            .list_workflow_runs("wf_disabled", 5)
            .await
            .unwrap()
            .is_empty());

        // Same minute tick deduplicates and does not spawn another run.
        tick_cron_workflows_at(
            &coord,
            vec![wf_enabled.clone()],
            &mut fired,
            &shutdown_rx,
            &mut tasks,
            jan1,
        );
        assert!(tasks.is_empty());

        // Next minute prunes the 00:00 entry when no node matches 00:01.
        let jan1_0001 = Local.with_ymd_and_hms(2026, 1, 1, 0, 1, 0).unwrap();
        tick_cron_workflows_at(
            &coord,
            vec![wf_enabled.clone()],
            &mut fired,
            &shutdown_rx,
            &mut tasks,
            jan1_0001,
        );
        assert!(fired.is_empty());
        assert!(tasks.is_empty());

        // When shutdown is active, tick_cron_workflows_at returns immediately without mutating state.
        shutdown_tx.send(true).unwrap();
        let wf_every = make_workflow(
            "wf_every",
            vec![make_cron_node(
                "c1",
                "trigger_cron",
                json!({"cron": "* * * * *"}),
            )],
        );
        tick_cron_workflows_at(
            &coord,
            vec![wf_every],
            &mut fired,
            &shutdown_rx,
            &mut tasks,
            jan1_0001,
        );
        assert!(fired.is_empty());
        assert!(tasks.is_empty());

        coord.shutdown_log_writer().await;
    }
}
