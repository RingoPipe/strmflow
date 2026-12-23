use crate::job_control::JobControl;
use crate::models::{SyncExecutionStats, SyncTriggerMode};

fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

pub(in crate::engine) fn record_full_sync_metrics(
    mode: SyncTriggerMode,
    dry_run: bool,
    stats_and_cancel: Result<(&SyncExecutionStats, bool), &anyhow::Error>,
    ctrl: Option<&JobControl>,
    elapsed_secs: f64,
) {
    if dry_run {
        return;
    }
    let sync_mode = match mode {
        SyncTriggerMode::FullTree => "full_tree",
        SyncTriggerMode::FullLocal => "full_local",
        SyncTriggerMode::IncrementalApi => "incremental",
        SyncTriggerMode::RealtimeWebhook => "realtime_webhook",
    };
    let outcome = match stats_and_cancel {
        Ok((stats, was_cancelled)) => {
            if !stats.errors.is_empty() {
                "error"
            } else if was_cancelled {
                "cancelled"
            } else {
                "success"
            }
        }
        Err(err) => {
            if ctrl.is_some_and(|c| c.is_cancelled()) || is_cancelled_error(err) {
                "cancelled"
            } else {
                "error"
            }
        }
    };
    crate::metrics::record_sync_run(sync_mode, outcome, elapsed_secs);
}
