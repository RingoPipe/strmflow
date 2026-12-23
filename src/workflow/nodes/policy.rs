use super::control;
use crate::models::WorkflowNode;
use std::time::Duration;

pub(crate) fn is_cooperative_engine_node(kind: &str) -> bool {
    #[cfg(test)]
    if kind == "test_coop_engine" {
        return true;
    }
    matches!(
        kind,
        "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync"
    )
}

pub(crate) fn resolve_node_timeout(node: &WorkflowNode) -> Option<Duration> {
    if let Some(secs) = node
        .config
        .get("timeout_secs")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        return Some(Duration::from_secs_f64(secs.min(86_400.0)));
    }

    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" | "condition"
        | "merge" => Some(Duration::from_secs(30)),
        "delay" => {
            let delay_secs = control::parse_delay_seconds(&node.config);
            Some(Duration::from_secs_f64(delay_secs + 5.0))
        }
        "http_request" | "rclone_refresh" | "emby_refresh" | "notify_message" => {
            Some(Duration::from_secs(120))
        }
        // Long-running engine nodes manage their own locks and background workers;
        // timeouts are strictly opt-in unless `timeout_secs` is explicitly configured.
        "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync"
        | "media_migrate" => None,
        #[cfg(test)]
        "test_coop_engine" => None,
        _ => Some(Duration::from_secs(60)),
    }
}

pub(super) fn format_timeout_secs(dur: Duration) -> String {
    let secs = dur.as_secs_f64();
    if (secs - secs.round()).abs() < 1e-6 {
        format!("{}s", secs.round() as u64)
    } else {
        format!("{:.2}s", secs)
    }
}
