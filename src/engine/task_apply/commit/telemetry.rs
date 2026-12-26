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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::state::{
        PrevalidatedStrmCreates, TaskApplyPlan, TaskApplyRules,
    };
    use crate::engine::task_apply::test_harness::{make_test_coord, make_test_task};
    use crate::engine::CircuitBreakerReason;
    use crate::models::SyncExecutionStats;
    use std::time::Instant;
    use tempfile::TempDir;

    fn make_local_out(task: &SyncTask) -> TaskLocalApplyOutput {
        TaskLocalApplyOutput {
            stats: SyncExecutionStats::default(),
            plan: TaskApplyPlan::default(),
            rules: TaskApplyRules::from_task(task),
            prevalidated_strms: PrevalidatedStrmCreates::default(),
            candidate_events: Vec::new(),
            pending_meta_dls: Vec::new(),
            pending_meta_ups: Vec::new(),
            pending_oversized_meta: Vec::new(),
            staged_meta_downloads: None,
            deferred_pending_approval: None,
            triggered_cb_log: None,
            oversized_meta_log: None,
            strms_applied_pre_commit: false,
            t0: Instant::now(),
        }
    }

    #[test]
    fn build_approval_telemetry_respects_dry_run_skip_and_silent_ignored_rules() {
        let tmp = TempDir::new().unwrap();
        let mut task = make_test_task("t1", "T1", "drv1", tmp.path());
        task.oversized_meta_approval_enabled = false;
        task.max_meta_size_mb = 25;

        // Nothing to report -> None.
        let mut out = make_local_out(&task);
        assert!(build_approval_telemetry(&task, false, false, &mut out).is_none());

        // dry_run suppresses telemetry even when logs exist, while consuming them.
        let mut out = make_local_out(&task);
        out.triggered_cb_log = Some((CircuitBreakerReason::Count, "cb msg".into()));
        assert!(build_approval_telemetry(&task, true, false, &mut out).is_none());
        assert!(out.triggered_cb_log.is_none());

        // skip_local_deletes also suppresses telemetry.
        let mut out = make_local_out(&task);
        out.oversized_meta_log = Some(("batch1".into(), 2, "oversized".into()));
        assert!(build_approval_telemetry(&task, false, true, &mut out).is_none());
        assert!(out.oversized_meta_log.is_none());

        // Silent ignored oversized metadata when approval is disabled.
        let mut out = make_local_out(&task);
        out.stats.meta_oversize_skipped = 3;
        let tel = build_approval_telemetry(&task, false, false, &mut out)
            .expect("expected silent ignored telemetry");
        assert_eq!(tel.silent_ignored_oversized, 3);
        assert_eq!(tel.max_meta_size_mb, 25);
        assert!(tel.triggered_cb_log.is_none());
        assert!(tel.oversized_meta_log.is_none());

        // When approval is enabled, silent_ignored_oversized stays 0.
        task.oversized_meta_approval_enabled = true;
        let mut out = make_local_out(&task);
        out.stats.meta_oversize_skipped = 3;
        assert!(build_approval_telemetry(&task, false, false, &mut out).is_none());
    }

    #[tokio::test]
    async fn emit_deferred_approval_telemetry_dispatches_all_variants() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("telemetry.db"));
        let items = vec![
            DeferredApprovalTelemetry {
                task_id: "t1".into(),
                task_name: "Task1".into(),
                max_meta_size_mb: 50,
                triggered_cb_log: Some((CircuitBreakerReason::Ratio, "ratio trip".into())),
                oversized_meta_log: Some(("b1".into(), 2, "oversized batch".into())),
                silent_ignored_oversized: 0,
            },
            DeferredApprovalTelemetry {
                task_id: "t2".into(),
                task_name: "Task2".into(),
                max_meta_size_mb: 50,
                triggered_cb_log: None,
                oversized_meta_log: None,
                silent_ignored_oversized: 4,
            },
        ];
        coord.emit_deferred_approval_telemetry(&items);
        coord.shutdown_log_writer().await;
    }
}
