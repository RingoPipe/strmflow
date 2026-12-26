use super::runner::execute_workflow;
use crate::engine::SyncCoordinator;
use crate::models::WorkflowNode;
use serde_json::Value;
use std::sync::Arc;

fn matches_optional_filter(cfg: &Value, key: &str, expected: Option<&str>) -> bool {
    let Some(exp) = expected else {
        return true;
    };
    let filter_val = cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
    filter_val.is_empty() || filter_val == exp
}

fn matches_payload_filter(cfg: &Value, payload: &Value, key: &str) -> bool {
    let filter_val = cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
    if filter_val.is_empty() {
        return true;
    }
    payload
        .get(key)
        .and_then(|v| v.as_str())
        .is_some_and(|actual| actual.trim() == filter_val)
}

pub(crate) fn matches_event_trigger(
    node: &WorkflowNode,
    event_type: &str,
    drive_id: Option<&str>,
    task_id: Option<&str>,
    payload: &Value,
) -> bool {
    if node.kind != "trigger_event" {
        return false;
    }
    let cfg_et = node
        .config
        .get("event_type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    cfg_et == event_type
        && matches_optional_filter(&node.config, "drive_id", drive_id)
        && matches_optional_filter(&node.config, "task_id", task_id)
        && matches_payload_filter(&node.config, payload, "account_id")
        && matches_payload_filter(&node.config, payload, "pool_id")
        && matches_payload_filter(&node.config, payload, "mount_rule_id")
}

fn is_expected_dispatch_skip(coord: &SyncCoordinator, err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    coord.is_shutting_down()
        || msg.contains("正在运行中，已跳过重复触发")
        || msg.contains("服务正在关闭")
}

pub(in crate::workflow) fn log_background_workflow_error(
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
                .filter(|n| {
                    matches_event_trigger(n, &et, drive_id.as_deref(), task_id.as_deref(), &payload)
                })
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
                if *rx.borrow() || c.is_shutting_down() {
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
                if *rx.borrow() || c.is_shutting_down() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_trigger_node(config: Value) -> WorkflowNode {
        WorkflowNode {
            id: "n1".to_string(),
            kind: "trigger_event".to_string(),
            label: "Trigger".to_string(),
            x: 0.0,
            y: 0.0,
            config,
            on_error: crate::models::WorkflowErrorPolicy::Stop,
        }
    }

    #[test]
    fn test_matches_event_trigger_with_health_event_filters() {
        let pool_node = make_trigger_node(json!({
            "event_type": "pool_degraded",
            "account_id": "acc-1",
            "pool_id": "pool-a"
        }));
        assert!(matches_event_trigger(
            &pool_node,
            "pool_degraded",
            None,
            None,
            &json!({"account_id": "acc-1", "pool_id": "pool-a"})
        ));
        assert!(!matches_event_trigger(
            &pool_node,
            "pool_degraded",
            None,
            None,
            &json!({"account_id": "acc-2", "pool_id": "pool-a"})
        ));
        assert!(!matches_event_trigger(
            &pool_node,
            "pool_degraded",
            None,
            None,
            &json!({"pool_id": "pool-a"})
        ));

        let wildcard_pool = make_trigger_node(json!({
            "event_type": "pool_degraded"
        }));
        assert!(matches_event_trigger(
            &wildcard_pool,
            "pool_degraded",
            None,
            None,
            &json!({"account_id": "acc-2"})
        ));

        let watch_node = make_trigger_node(json!({
            "event_type": "watch_renewal_failed",
            "drive_id": "drv-1"
        }));
        assert!(matches_event_trigger(
            &watch_node,
            "watch_renewal_failed",
            Some("drv-1"),
            None,
            &json!({"drive_id": "drv-1"})
        ));
        assert!(!matches_event_trigger(
            &watch_node,
            "watch_renewal_failed",
            Some("drv-2"),
            None,
            &json!({"drive_id": "drv-2"})
        ));

        let mount_node = make_trigger_node(json!({
            "event_type": "mount_dropped",
            "mount_rule_id": "rule-1"
        }));
        assert!(matches_event_trigger(
            &mount_node,
            "mount_dropped",
            None,
            None,
            &json!({"mount_rule_id": "rule-1"})
        ));
        assert!(!matches_event_trigger(
            &mount_node,
            "mount_dropped",
            None,
            None,
            &json!({"mount_rule_id": "rule-2"})
        ));
    }

    #[test]
    fn test_matches_event_trigger_kind_task_id_and_payload_edge_cases() {
        let mut non_event = make_trigger_node(json!({"event_type": "task_done"}));
        non_event.kind = "trigger_manual".to_string();
        assert!(!matches_event_trigger(
            &non_event,
            "task_done",
            None,
            None,
            &json!({})
        ));

        let task_node = make_trigger_node(json!({
            "event_type": "task_done",
            "task_id": " task-1 ",
            "account_id": " acc-1 "
        }));
        assert!(!matches_event_trigger(
            &task_node,
            "other_event",
            None,
            Some("task-1"),
            &json!({"account_id": "acc-1"})
        ));
        assert!(matches_event_trigger(
            &task_node,
            "task_done",
            None,
            Some("task-1"),
            &json!({"account_id": "  acc-1  "})
        ));
        assert!(!matches_event_trigger(
            &task_node,
            "task_done",
            None,
            Some("task-2"),
            &json!({"account_id": "acc-1"})
        ));
        // When event carries no task_id (None), optional filter does not reject it.
        assert!(matches_event_trigger(
            &task_node,
            "task_done",
            None,
            None,
            &json!({"account_id": "acc-1"})
        ));
        // Non-string payload value fails a configured payload filter.
        assert!(!matches_event_trigger(
            &task_node,
            "task_done",
            None,
            Some("task-1"),
            &json!({"account_id": 123})
        ));

        // Surrounding whitespace in configured event_type is trimmed before comparison.
        let padded_event = make_trigger_node(json!({"event_type": "  task_done  "}));
        assert!(matches_event_trigger(
            &padded_event,
            "task_done",
            None,
            None,
            &json!({})
        ));
        let empty_event = make_trigger_node(json!({"event_type": "   "}));
        assert!(!matches_event_trigger(
            &empty_event,
            "task_done",
            None,
            None,
            &json!({})
        ));
    }
}
