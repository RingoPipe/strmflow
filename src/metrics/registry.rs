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
        .map_err(|e| anyhow!("Failed to configure Prometheus histogram buckets: {}", e))?
        .install_recorder()
        .map_err(|e| anyhow!("Failed to install Prometheus metrics recorder: {}", e))?;

    register_metric_descriptions();

    let _ = PROMETHEUS_HANDLE.set(handle.clone());
    Ok(handle)
}
