use anyhow::{anyhow, Result};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use parking_lot::Mutex;
use std::sync::OnceLock;

use super::descriptions::register_metric_descriptions;

/// Standard Prometheus histogram buckets (in seconds) covering sub-millisecond DB/HTTP
/// operations up to 60-second sync and workflow runs.
const SECONDS_BUCKETS: &[f64] = &[
    0.0005, 0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0,
];

static PROMETHEUS_HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();
static PROMETHEUS_INIT_LOCK: Mutex<()> = Mutex::new(());

/// Optional CLI / environment overrides for the `/metrics` endpoint access controls.
#[derive(Debug, Clone, Default)]
pub struct MetricsRuntimeOverrides {
    pub enabled: Option<bool>,
    pub token: Option<String>,
    pub loopback_only: Option<bool>,
}

/// Installs the global Prometheus metrics recorder once per process and returns a cloneable
/// `PrometheusHandle` for rendering `/metrics` scrapes.
///
/// # Errors
///
/// Returns an error if configuring Prometheus histogram buckets or installing the global
/// recorder fails on first initialization.
pub fn install_prometheus_recorder() -> Result<PrometheusHandle> {
    if let Some(handle) = PROMETHEUS_HANDLE.get() {
        return Ok(handle.clone());
    }

    let _init_guard = PROMETHEUS_INIT_LOCK.lock();
    if let Some(handle) = PROMETHEUS_HANDLE.get() {
        return Ok(handle.clone());
    }

    let handle = PrometheusBuilder::new()
        .set_buckets_for_metric(Matcher::Suffix("_seconds".to_string()), SECONDS_BUCKETS)
        .map_err(|e| anyhow!("Failed to configure Prometheus histogram buckets: {e}"))?
        .install_recorder()
        .map_err(|e| anyhow!("Failed to install Prometheus metrics recorder: {e}"))?;

    register_metric_descriptions();

    let _ = PROMETHEUS_HANDLE.set(handle.clone());
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_buckets_are_positive_finite_and_strictly_ascending() {
        assert!(!SECONDS_BUCKETS.is_empty());
        assert_eq!(SECONDS_BUCKETS.first().copied(), Some(0.0005));
        assert_eq!(SECONDS_BUCKETS.last().copied(), Some(60.0));
        for bucket in SECONDS_BUCKETS {
            assert!(bucket.is_finite() && *bucket > 0.0);
        }
        for pair in SECONDS_BUCKETS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "histogram buckets must be strictly ascending: {} < {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn metrics_runtime_overrides_default_and_clone() {
        let default_overrides = MetricsRuntimeOverrides::default();
        assert_eq!(default_overrides.enabled, None);
        assert_eq!(default_overrides.token, None);
        assert_eq!(default_overrides.loopback_only, None);

        let custom = MetricsRuntimeOverrides {
            enabled: Some(true),
            token: Some("scrape-secret".to_string()),
            loopback_only: Some(false),
        };
        let cloned = custom.clone();
        assert_eq!(cloned.enabled, Some(true));
        assert_eq!(cloned.token.as_deref(), Some("scrape-secret"));
        assert_eq!(cloned.loopback_only, Some(false));
        assert!(format!("{cloned:?}").contains("scrape-secret"));
    }

    #[test]
    fn install_prometheus_recorder_is_idempotent_concurrently_and_renders_buckets_and_metadata() {
        let handles: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| install_prometheus_recorder().expect("install recorder")))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        assert_eq!(handles.len(), 4);

        // Emit a _seconds histogram sample so Prometheus renders the configured bucket boundaries.
        crate::metrics::record_gdrive_rate_slot_wait(std::time::Duration::from_millis(12));
        let rendered = handles[0].render();

        // Pre-initialized counters and descriptions must be present in the scrape output.
        for expected in [
            "strmflow_log_dropped_events_total",
            "strmflow_log_write_errors_total",
            "strmflow_updater_restart_lease_expirations_total",
            "# TYPE strmflow_gdrive_rate_slot_wait_seconds histogram",
            "strmflow_gdrive_rate_slot_wait_seconds_bucket{le=\"0.0005\"}",
            "strmflow_gdrive_rate_slot_wait_seconds_bucket{le=\"60\"}",
            "strmflow_gdrive_rate_slot_wait_seconds_bucket{le=\"+Inf\"}",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered Prometheus metrics"
            );
        }
    }
}
