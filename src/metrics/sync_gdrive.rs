use metrics::{counter, gauge, histogram};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_ACTIVE_JOB_KIND_LEN: usize = 64;
const MAX_ACTIVE_JOB_KINDS: usize = 64;

struct BoundedJobGaugeMap {
    max_kinds: usize,
    counts: HashMap<String, u64>,
}

impl BoundedJobGaugeMap {
    fn new(max_kinds: usize) -> Self {
        Self {
            max_kinds: max_kinds.max(1),
            counts: HashMap::new(),
        }
    }

    fn normalize_kind(raw: &str) -> &str {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= MAX_ACTIVE_JOB_KIND_LEN
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            trimmed
        } else {
            "other"
        }
    }

    fn resolve_key<'a>(&self, kind: &'a str) -> &'a str {
        let normalized = Self::normalize_kind(kind);
        if normalized == "other"
            || self.counts.contains_key(normalized)
            || self.counts.len() < self.max_kinds
        {
            normalized
        } else {
            "other"
        }
    }

    fn inc(&mut self, kind: &str) -> (String, u64) {
        let key = self.resolve_key(kind).to_string();
        let entry = self.counts.entry(key.clone()).or_insert(0);
        *entry = entry.saturating_add(1);
        (key, *entry)
    }

    fn dec(&mut self, kind: &str) -> (String, u64) {
        let key = self.resolve_key(kind).to_string();
        let entry = self.counts.entry(key.clone()).or_insert(0);
        *entry = entry.saturating_sub(1);
        (key, *entry)
    }
}

static ACTIVE_JOB_COUNTS: LazyLock<Mutex<BoundedJobGaugeMap>> =
    LazyLock::new(|| Mutex::new(BoundedJobGaugeMap::new(MAX_ACTIVE_JOB_KINDS)));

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

fn sanitize_duration_secs(duration_secs: f64) -> f64 {
    if duration_secs.is_finite() && duration_secs > 0.0 {
        duration_secs
    } else {
        0.0
    }
}

pub fn record_sync_run(mode: &'static str, outcome: &'static str, duration_secs: f64) {
    counter!(
        "strmflow_sync_runs_total",
        "mode" => mode,
        "outcome" => outcome
    )
    .increment(1);
    histogram!("strmflow_sync_duration_seconds", "mode" => mode)
        .record(sanitize_duration_secs(duration_secs));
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
        .record(sanitize_duration_secs(duration_secs));
}

pub fn inc_active_job(kind: &str) {
    let (label, count) = ACTIVE_JOB_COUNTS.lock().inc(kind);
    gauge!("strmflow_active_jobs", "kind" => label).set(count as f64);
}

pub fn dec_active_job(kind: &str) {
    let (label, count) = ACTIVE_JOB_COUNTS.lock().dec(kind);
    gauge!("strmflow_active_jobs", "kind" => label).set(count as f64);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_duration_secs_clamps_negative_and_non_finite_values_to_zero() {
        assert_eq!(sanitize_duration_secs(1.25), 1.25);
        assert_eq!(sanitize_duration_secs(0.0), 0.0);
        assert_eq!(sanitize_duration_secs(-0.0), 0.0);
        assert_eq!(sanitize_duration_secs(-3.5), 0.0);
        assert_eq!(sanitize_duration_secs(f64::NAN), 0.0);
        assert_eq!(sanitize_duration_secs(f64::INFINITY), 0.0);
        assert_eq!(sanitize_duration_secs(f64::NEG_INFINITY), 0.0);
    }

    #[test]
    fn sync_gdrive_metrics_render_and_bound_workflow_status_labels() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");

        record_gdrive_api_call("ok_unit", Duration::from_millis(15));
        record_gdrive_rate_slot_wait(Duration::from_millis(4));
        record_gdrive_retry("GET", "rate_limit_unit");
        record_gdrive_pool_error("quota_unit");
        record_gdrive_download_size_limit_rejection("preflight_unit");

        record_sync_run("full_tree_unit", "ok_unit", f64::INFINITY);
        record_sync_run("full_tree_unit", "ok_unit", -2.0);
        record_sync_incremental_overflow();

        for status in ["success", "partial", "failed", "cancelled"] {
            record_workflow_run(status, 0.25);
        }
        // Unknown or adversarial status values collapse to "other".
        record_workflow_run("weird_status_xyz", f64::NAN);

        inc_active_job("sync_unit_job");
        dec_active_job("sync_unit_job");
        set_pending_approval_batches(2);
        set_pending_oversized_meta_batches(1);
        record_oversized_meta_skipped("full_unit", "gdrive_unit");
        record_oversized_meta_action("approve_unit");
        record_circuit_breaker_trigger("incremental_unit", "threshold_unit");

        let rendered = handle.render();
        assert!(!rendered.contains("weird_status_xyz"));
        for expected in [
            "strmflow_gdrive_api_calls_total{outcome=\"ok_unit\"}",
            "strmflow_gdrive_api_call_duration_seconds_count{outcome=\"ok_unit\"}",
            "strmflow_gdrive_rate_slot_wait_seconds_count",
            "strmflow_gdrive_retries_total{method=\"GET\",reason=\"rate_limit_unit\"}",
            "strmflow_gdrive_pool_errors_total{kind=\"quota_unit\"}",
            "strmflow_gdrive_download_size_limit_rejections_total{stage=\"preflight_unit\"}",
            "strmflow_sync_runs_total{mode=\"full_tree_unit\",outcome=\"ok_unit\"}",
            "strmflow_sync_duration_seconds_sum{mode=\"full_tree_unit\"} 0",
            "strmflow_sync_incremental_overflow_total",
            "strmflow_workflow_runs_total{status=\"success\"}",
            "strmflow_workflow_runs_total{status=\"partial\"}",
            "strmflow_workflow_runs_total{status=\"failed\"}",
            "strmflow_workflow_runs_total{status=\"cancelled\"}",
            "strmflow_workflow_runs_total{status=\"other\"}",
            "strmflow_active_jobs{kind=\"sync_unit_job\"} 0",
            "strmflow_pending_approval_batches",
            "strmflow_pending_oversized_meta_batches",
            "strmflow_oversized_meta_skipped_total{mode=\"full_unit\",source=\"gdrive_unit\"}",
            "strmflow_oversized_meta_actions_total{action=\"approve_unit\"}",
            "strmflow_circuit_breaker_triggers_total{mode=\"incremental_unit\",reason=\"threshold_unit\"}",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered Prometheus output"
            );
        }
    }

    #[test]
    fn sync_gdrive_metrics_handle_extreme_durations_and_adversarial_workflow_statuses() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");
        for status in ["", "SUCCESS", "failed\ninjected=\"1\"", "status,bad"] {
            record_workflow_run(status, f64::NEG_INFINITY);
            record_workflow_run(status, f64::MAX);
        }
        record_gdrive_api_call("boundary_ok", Duration::ZERO);
        record_gdrive_api_call("boundary_ok", Duration::MAX);
        record_gdrive_rate_slot_wait(Duration::ZERO);
        record_gdrive_rate_slot_wait(Duration::MAX);
        set_pending_approval_batches(usize::MAX);
        set_pending_oversized_meta_batches(usize::MAX);

        let rendered = handle.render();
        assert!(!rendered.contains("injected=\"1\""));
        assert!(!rendered.contains("status,bad"));
    }

    #[test]
    fn active_job_gauge_bounds_cardinality_sanitizes_labels_and_saturates_at_zero() {
        let mut map = BoundedJobGaugeMap::new(2);
        assert_eq!(map.inc("job_a"), ("job_a".to_string(), 1));
        assert_eq!(map.inc("job_b"), ("job_b".to_string(), 1));
        // Third distinct kind collapses into "other" once the cap is reached.
        assert_eq!(map.inc("job_c"), ("other".to_string(), 1));
        assert_eq!(map.dec("job_c"), ("other".to_string(), 0));
        // Extra decrement saturates at 0 instead of going negative.
        assert_eq!(map.dec("job_c"), ("other".to_string(), 0));

        // Adversarial/invalid labels collapse to "other".
        for bad in [
            "",
            "  ",
            "bad\nkind",
            "a,b=c",
            &"k".repeat(MAX_ACTIVE_JOB_KIND_LEN + 1),
        ] {
            assert_eq!(BoundedJobGaugeMap::normalize_kind(bad), "other");
        }
    }
}
