use metrics::{counter, gauge, histogram};
use std::time::Duration;

pub fn record_gdrive_api_call(outcome: &'static str, duration: Duration) {
    counter!("strmflow_gdrive_api_calls_total", "outcome" => outcome).increment(1);
    histogram!(
        "strmflow_gdrive_api_call_duration_seconds",
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_gdrive_rate_slot_wait(wait: Duration) {
    histogram!("strmflow_gdrive_rate_slot_wait_seconds").record(wait.as_secs_f64());
}

pub fn record_gdrive_retry(method: &'static str, reason: &'static str) {
    counter!(
        "strmflow_gdrive_retries_total",
        "method" => method,
        "reason" => reason
    )
    .increment(1);
}

pub fn record_gdrive_pool_error(kind: &'static str) {
    counter!(
        "strmflow_gdrive_pool_errors_total",
        "kind" => kind
    )
    .increment(1);
}

pub fn record_gdrive_download_size_limit_rejection(stage: &'static str) {
    counter!(
        "strmflow_gdrive_download_size_limit_rejections_total",
        "stage" => stage
    )
    .increment(1);
}

pub fn record_sync_run(mode: &'static str, outcome: &'static str, duration_secs: f64) {
    counter!(
        "strmflow_sync_runs_total",
        "mode" => mode,
        "outcome" => outcome
    )
    .increment(1);
    histogram!("strmflow_sync_duration_seconds", "mode" => mode).record(duration_secs.max(0.0));
}

pub fn record_sync_incremental_overflow() {
    counter!("strmflow_sync_incremental_overflow_total").increment(1);
}

pub fn record_workflow_run(status: &str, duration_secs: f64) {
    let status_label: &'static str = match status {
        "success" => "success",
        "partial" => "partial",
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => "other",
    };
    counter!("strmflow_workflow_runs_total", "status" => status_label).increment(1);
    histogram!("strmflow_workflow_duration_seconds", "status" => status_label)
        .record(duration_secs.max(0.0));
}

pub fn inc_active_job(kind: &str) {
    gauge!("strmflow_active_jobs", "kind" => kind.to_string()).increment(1.0);
}

pub fn dec_active_job(kind: &str) {
    gauge!("strmflow_active_jobs", "kind" => kind.to_string()).decrement(1.0);
}

pub fn set_pending_approval_batches(count: usize) {
    gauge!("strmflow_pending_approval_batches").set(count as f64);
}

pub fn set_pending_oversized_meta_batches(count: usize) {
    gauge!("strmflow_pending_oversized_meta_batches").set(count as f64);
}

pub fn record_oversized_meta_skipped(mode: &'static str, source: &'static str) {
    counter!(
        "strmflow_oversized_meta_skipped_total",
        "mode" => mode,
        "source" => source
    )
    .increment(1);
}

pub fn record_oversized_meta_action(action: &'static str) {
    counter!("strmflow_oversized_meta_actions_total", "action" => action).increment(1);
}

pub fn record_circuit_breaker_trigger(mode: &'static str, reason: &'static str) {
    counter!(
        "strmflow_circuit_breaker_triggers_total",
        "mode" => mode,
        "reason" => reason
    )
    .increment(1);
}
