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
            if ctrl.is_some_and(JobControl::is_cancelled) || is_cancelled_error(err) {
                "cancelled"
            } else {
                "error"
            }
        }
    };
    crate::metrics::record_sync_run(sync_mode, outcome, elapsed_secs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn is_cancelled_error_matches_expected_cancellation_messages() {
        assert!(is_cancelled_error(&anyhow!("任务已取消")));
        assert!(is_cancelled_error(&anyhow!("同步任务已手动停止")));
        assert!(!is_cancelled_error(&anyhow!("network timeout")));
    }

    #[test]
    fn record_full_sync_metrics_handles_dry_run_and_all_outcomes() {
        let mut ok_stats = SyncExecutionStats::default();
        let ctrl = JobControl::new();
        record_full_sync_metrics(
            SyncTriggerMode::FullTree,
            true,
            Ok((&ok_stats, false)),
            Some(&ctrl),
            0.1,
        );
        record_full_sync_metrics(
            SyncTriggerMode::FullLocal,
            false,
            Ok((&ok_stats, false)),
            None,
            0.2,
        );
        record_full_sync_metrics(
            SyncTriggerMode::IncrementalApi,
            false,
            Ok((&ok_stats, true)),
            None,
            0.3,
        );
        ok_stats.errors.push("boom".to_string());
        record_full_sync_metrics(
            SyncTriggerMode::RealtimeWebhook,
            false,
            Ok((&ok_stats, false)),
            None,
            0.4,
        );
        ctrl.cancel();
        let err = anyhow!("io error");
        record_full_sync_metrics(
            SyncTriggerMode::FullTree,
            false,
            Err(&err),
            Some(&ctrl),
            0.5,
        );
    }
}
