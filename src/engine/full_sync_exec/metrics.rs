use crate::job_control::JobControl;
use crate::models::{SyncExecutionStats, SyncTriggerMode};

fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

fn resolve_full_sync_metric_labels(
    mode: SyncTriggerMode,
    dry_run: bool,
    stats_and_cancel: Result<(&SyncExecutionStats, bool), &anyhow::Error>,
    ctrl: Option<&JobControl>,
) -> Option<(&'static str, &'static str)> {
    if dry_run {
        return None;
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
    Some((sync_mode, outcome))
}

pub(in crate::engine) fn record_full_sync_metrics(
    mode: SyncTriggerMode,
    dry_run: bool,
    stats_and_cancel: Result<(&SyncExecutionStats, bool), &anyhow::Error>,
    ctrl: Option<&JobControl>,
    elapsed_secs: f64,
) {
    let Some((sync_mode, outcome)) =
        resolve_full_sync_metric_labels(mode, dry_run, stats_and_cancel, ctrl)
    else {
        return;
    };
    crate::metrics::record_sync_run(sync_mode, outcome, elapsed_secs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    fn parse_counter(rendered: &str, key: &str) -> u64 {
        rendered
            .lines()
            .find_map(|line| {
                let mut parts = line.split_whitespace();
                let metric = parts.next()?;
                let value = parts.next()?;
                (metric == key).then(|| value.parse::<u64>().ok()).flatten()
            })
            .unwrap_or(0)
    }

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

        // Dry run emits no metric labels.
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::FullTree,
                true,
                Ok((&ok_stats, false)),
                Some(&ctrl),
            ),
            None
        );

        // Success and cancelled Ok branches.
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::FullLocal,
                false,
                Ok((&ok_stats, false)),
                None,
            ),
            Some(("full_local", "success"))
        );
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::IncrementalApi,
                false,
                Ok((&ok_stats, true)),
                None,
            ),
            Some(("incremental", "cancelled"))
        );

        // Errors in stats take precedence over was_cancelled.
        ok_stats.errors.push("boom".to_string());
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::RealtimeWebhook,
                false,
                Ok((&ok_stats, false)),
                None,
            ),
            Some(("realtime_webhook", "error"))
        );
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::RealtimeWebhook,
                false,
                Ok((&ok_stats, true)),
                None,
            ),
            Some(("realtime_webhook", "error"))
        );

        // Err branches: generic error, cancelled error text, and cancelled JobControl.
        let io_err = anyhow!("io error");
        let cancel_err = anyhow!("任务已取消");
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::FullTree,
                false,
                Err(&io_err),
                Some(&ctrl),
            ),
            Some(("full_tree", "error"))
        );
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::FullTree,
                false,
                Err(&cancel_err),
                None,
            ),
            Some(("full_tree", "cancelled"))
        );
        ctrl.cancel();
        assert_eq!(
            resolve_full_sync_metric_labels(
                SyncTriggerMode::FullTree,
                false,
                Err(&io_err),
                Some(&ctrl),
            ),
            Some(("full_tree", "cancelled"))
        );

        // Verify record_full_sync_metrics records into the Prometheus counter.
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
        let key = r#"strmflow_sync_runs_total{mode="realtime_webhook",outcome="success"}"#;
        let before = parse_counter(&handle.render(), key);
        let clean_stats = SyncExecutionStats::default();
        record_full_sync_metrics(
            SyncTriggerMode::RealtimeWebhook,
            false,
            Ok((&clean_stats, false)),
            None,
            0.25,
        );
        let after = parse_counter(&handle.render(), key);
        assert!(
            after > before,
            "expected {key} to increment (before={before}, after={after})"
        );
    }
}
