use super::super::super::SyncCoordinator;
use super::super::state::{DeferredApprovalTelemetry, TaskLocalApplyOutput};
use crate::models::SyncTask;

pub(in super::super) fn emit_deferred_approval_telemetry(
    coord: &SyncCoordinator,
    items: &[DeferredApprovalTelemetry],
) {
    for item in items {
        if let Some((reason, ref msg)) = item.triggered_cb_log {
            crate::metrics::record_circuit_breaker_trigger("incremental", reason.as_str());
            coord.emit_log("WARN", "DeleteGuard", msg);
        }
        if let Some((ref batch_id, item_count, ref msg)) = item.oversized_meta_log {
            crate::metrics::record_oversized_meta_action("enqueued");
            tracing::warn!(
                task_id = %item.task_id,
                batch_id = %batch_id,
                item_count,
                limit_mb = item.max_meta_size_mb,
                "Enqueued oversized metadata approval batch"
            );
            coord.emit_log("WARN", "OversizedMetaGuard", msg);
        } else if item.silent_ignored_oversized > 0 {
            crate::metrics::record_oversized_meta_action("silent_ignored");
            tracing::info!(
                task_id = %item.task_id,
                skipped = item.silent_ignored_oversized,
                limit_mb = item.max_meta_size_mb,
                "Silently ignored oversized metadata files because approval reminders are disabled"
            );
            coord.emit_log(
                "INFO",
                "OversizedMetaGuard",
                format!(
                    "任务 '{}' 跳过了 {} 个超过 {} MB 上限的元数据文件（已关闭待办提醒，自动静默忽略）",
                    item.task_name, item.silent_ignored_oversized, item.max_meta_size_mb
                ),
            );
        }
    }
}

pub(super) fn build_approval_telemetry(
    task: &SyncTask,
    dry_run: bool,
    skip_local_deletes: bool,
    local_out: &mut TaskLocalApplyOutput,
) -> Option<DeferredApprovalTelemetry> {
    let triggered_cb_log = local_out.triggered_cb_log.take();
    let oversized_meta_log = local_out.oversized_meta_log.take();
    if dry_run || skip_local_deletes {
        return None;
    }
    let silent_ignored_oversized = if oversized_meta_log.is_none()
        && local_out.stats.meta_oversize_skipped > 0
        && !task.oversized_meta_approval_enabled
    {
        local_out.stats.meta_oversize_skipped
    } else {
        0
    };
    if triggered_cb_log.is_some() || oversized_meta_log.is_some() || silent_ignored_oversized > 0 {
        Some(DeferredApprovalTelemetry {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            max_meta_size_mb: task.max_meta_size_mb,
            triggered_cb_log,
            oversized_meta_log,
            silent_ignored_oversized,
        })
    } else {
        None
    }
}
